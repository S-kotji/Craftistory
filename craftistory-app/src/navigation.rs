//! Responsive document tabs and flat search breadcrumbs. No toolbar or tree sort changes.
use super::*;
use crate::i18n_catalog::{UiKey,t};

pub(super) const TAB_MIN:f32=104.;
pub(super) const TAB_MAX:f32=180.;
pub(super) const TAB_GAP:f32=4.;
pub(super) const TAB_PADDING:f32=8.;
pub(super) const OVERFLOW_W:f32=84.;

pub(super) struct Partition { pub visible:Vec<i64>,pub hidden:Vec<i64>,pub width:f32 }

/// The visible tabs are a subsequence of open order. Keep the active tab in
/// that subsequence without reordering or dropping the underlying open list.
pub(super) fn partition(ids:&[i64],active:Option<i64>,available:f32)->Partition {
    let room=(available-2.*TAB_PADDING).max(0.);
    if ids.is_empty(){return Partition{visible:vec![],hidden:vec![],width:0.};}
    let capacity=((room+TAB_GAP)/(TAB_MIN+TAB_GAP)).floor() as usize;
    if ids.len()<=capacity {
        return Partition{visible:ids.to_vec(),hidden:vec![],width:((room-TAB_GAP*(ids.len()-1) as f32)/ids.len() as f32).min(TAB_MAX)};
    }
    let tab_room=(room-OVERFLOW_W-TAB_GAP).max(0.);
    let count=(((tab_room+TAB_GAP)/(TAB_MIN+TAB_GAP)).floor() as usize).max(1).min(ids.len());
    let mut visible=ids[..count].to_vec();
    if let Some(active)=active.filter(|id|ids.contains(id)&&!visible.contains(id)){visible[count-1]=active;}
    let set:HashSet<_>=visible.iter().copied().collect();
    let hidden=ids.iter().copied().filter(|id|!set.contains(id)).collect::<Vec<_>>();
    let width=if hidden.is_empty(){room.min(TAB_MAX)}else{((tab_room-TAB_GAP*(count-1) as f32)/count as f32).max(0.).min(TAB_MAX)};
    Partition{visible,hidden,width}
}

pub(super) fn parent_path(row:&PageRow,by_id:&HashMap<i64,&PageRow>)->String {
    let mut ancestors=Vec::new();let mut visited=HashSet::new();let mut parent=row.parent_id;
    while let Some(id)=parent {
        if !visited.insert(id){break;}
        let Some(ancestor)=by_id.get(&id) else{break;};
        ancestors.push(ancestor.title.as_str());parent=ancestor.parent_id;
    }
    ancestors.reverse();if ancestors.is_empty(){t(UiKey::WorldTreeProjectRoot).into()}else{ancestors.join(" / ")}
}

/// Every flat result has context, including same-name entries in the same
/// folder. ID qualification is display-only, never a lookup key.
pub(super) fn parent_labels<'a>(pages:&'a[PageRow],rows:impl IntoIterator<Item=&'a PageRow>)->HashMap<i64,String>{
    let by_id:HashMap<_,_>=pages.iter().map(|r|(r.id,r)).collect();
    let mut counts=HashMap::<(&str,String),usize>::new();let mut labels=Vec::new();
    for row in rows {
        let path=parent_path(row,&by_id);*counts.entry((row.title.as_str(),path.clone())).or_default()+=1;
        labels.push((row,path));
    }
    labels.into_iter().map(|(row,path)|{
        let duplicate=counts[&(row.title.as_str(),path.clone())]>1;
        (row.id,if duplicate{format!("{path} · #{}",row.id)}else{path})
    }).collect()
}

/// A short authored title stays exactly as before. In a narrow row retain
/// the last word as well as a readable beginning; a stable ID is visible
/// whenever clipping or an identical sibling would otherwise hide identity.
pub(super) fn page_title(value:&str,id:i64,available:f32,duplicate:bool)->String {
    let width=|s:&str|board_cards::label_width(s,FONT_UI,false);
    if !duplicate&&value.chars().take(129).count()<=128&&!value.chars().any(|c|c.is_control())&&width(value)<=available{return value.to_owned();}
    let id_label=format!("#{id}");
    let suffix=format!(" · {id_label}");
    let room=available-width(&suffix);
    if room<width("…"){return world_cards::name_line(&id_label,available,FONT_UI);}
    let mut compact=world_cards::name_line(value,room,FONT_UI);
    if compact.ends_with('…'){
        let tail=value.split_whitespace().last().unwrap_or("");
        if !tail.is_empty()&&tail.chars().take(65).count()<=64&&width(tail)+width("… ")<=room{
            let prefix=world_cards::name_line(value,(room-width(tail)-width(" ")).max(0.),FONT_UI);
            compact=if prefix.is_empty()||prefix=="…"{format!("… {tail}")}else{format!("{prefix} {tail}")};
        }
    }
    let label=format!("{compact}{suffix}");
    if width(&label)<=available{label}else{format!("{}{suffix}",world_cards::name_line(value,room,FONT_UI))}
}

/// Very narrow tabs may not fit both the beginning and the useful last
/// word. Prefer the latter (plus the same stable identity) over an identical
/// two-letter prefix. The full title remains in the tab's existing tooltip.
pub(super) fn tab_title(value:&str,id:i64,available:f32,duplicate:bool)->String {
    let shown=page_title(value,id,available,duplicate);
    let tail=value.split_whitespace().last().unwrap_or("");
    if shown==value||tail.is_empty()||tail==value||shown.contains(tail)||tail.chars().take(65).count()>64{return shown;}
    let suffix=format!(" #{id}");
    let width=|s:&str|board_cards::label_width(s,FONT_UI,false);
    let room=available-width(&suffix);
    let compact=world_cards::name_line(tail,room,FONT_UI);
    let label=format!("{compact}{suffix}");
    if !compact.is_empty()&&compact!="…"&&width(&label)<=available{label}else{shown}
}

/// Prefer the closest parent / ID when a deep breadcrumb needs ellipsis.
pub(super) fn clipped_path(value:&str,available:f32)->String {
    if board_cards::label_width(value,FONT_SMALL,false)<=available{return value.into();}
    if board_cards::label_width("…",FONT_SMALL,false)>available{return String::new();}
    let starts:Vec<_>=value.char_indices().map(|(i,_)|i).chain([value.len()]).collect();let(mut lo,mut hi)=(0,starts.len()-1);
    while lo<hi{let mid=(lo+hi)/2;if board_cards::label_width(&format!("…{}",value[starts[mid]..].trim_start()),FONT_SMALL,false)<=available{hi=mid;}else{lo=mid+1;}}
    format!("…{}",value[starts[lo]..].trim_start())
}

/// In a repeated, clipped search result a short root name is more useful
/// than an indistinguishable tail. Keep both when they fit the actual label
/// width; ordinary breadcrumbs and long roots retain the original behavior.
/// The result reports whether the complete root is visibly preserved.
pub(super) fn search_path(value:&str,root:&str,available:f32,repeated:bool)->(String,bool) {
    let clipped=clipped_path(value,available);
    if !repeated||clipped==value||root.is_empty(){return(clipped,false);}
    let prefix=format!("{root} / ");
    let Some(rest)=value.strip_prefix(&prefix) else{return(clipped,false);};
    let width=|s:&str|board_cards::label_width(s,FONT_SMALL,false);
    let room=available-width(&prefix);
    // Leave room for a useful tail, not just an ellipsis next to a root.
    if room<width("…xxxx"){return(clipped,false);}
    let tail=clipped_path(rest,room);
    let shown=format!("{prefix}{tail}");
    if !tail.is_empty()&&tail!="…"&&width(&shown)<=available{(shown,true)}else{(clipped,false)}
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::{layout,renderer,widget::Tree};
    fn software()->Renderer{Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)))}
    fn click(mut element:Element<'_,Message>,size:Size,point:Point)->Vec<Message>{
        let r=software();let mut tree=Tree::new(element.as_widget());let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
        let mut messages=vec![];let mut shell=iced::advanced::Shell::new(&mut messages);let mut clipboard=iced::advanced::clipboard::Null;
        let bounds=Rectangle::with_size(size);let cursor=mouse::Cursor::Available(point);
        for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
            let _=element.as_widget_mut().on_event(&mut tree,Event::Mouse(event),iced::advanced::Layout::new(&node),cursor,&r,&mut clipboard,&mut shell,&bounds);
        }
        drop(shell);messages
    }
    fn frame(app:&App,label:&str,w:u32,h:u32,dpi:f64){
        let Some(dir)=std::env::var_os("WW_NAVIGATION_FRAME_DIR") else{return;};
        let size=Size::new(w as f32,h as f32);let viewport=Rectangle::with_size(size);let element=app.main_view();let mut r=software();let mut tree=Tree::new(element.as_widget());
        let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
        element.as_widget().draw(&tree,&mut r,&app.theme(),&renderer::Style::default(),iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut r)=r else{panic!()};let (pw,ph)=((w as f64*dpi) as u32,(h as f64*dpi) as u32);
        let mut pix=tiny_skia::Pixmap::new(pw,ph).unwrap();let mut mask=tiny_skia::Mask::new(pw,ph).unwrap();let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(pw,ph),dpi);
        r.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],Color::WHITE,&[]);pix.save_png(PathBuf::from(dir).join(format!("{label}.png"))).unwrap();
    }
    // The full-window pane tree is movable and persisted by earlier tests.
    // Locate the actual painted button (84x28) and confirm its real message;
    // never assume a fixed position, or identify a button by its label alone.
    fn painted_quads(app:&App,size:Size)->Vec<Rectangle>{
        let element=app.main_view();let mut r=software();let mut tree=Tree::new(element.as_widget());let viewport=Rectangle::with_size(size);
        let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
        element.as_widget().draw(&tree,&mut r,&app.theme(),&renderer::Style::default(),iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut bounds=vec![];
        for layer in skia.layers(){for (quad,_) in &layer.quads{bounds.push(quad.bounds);}}
        bounds
    }
    fn overflow_hit(app:&App,screen:Size)->(Point,f32){
        let candidates=painted_quads(app,screen).into_iter().filter(|b|(b.width-OVERFLOW_W).abs()<0.1&&(b.height-28.).abs()<0.1).collect::<Vec<_>>();
        for rect in &candidates{
            let center=rect.center();
            if let Some(Message::TabOverflowOpen(width))=click(app.main_view(),screen,center).into_iter().find(|m|matches!(m,Message::TabOverflowOpen(_))){return(center,width);}
        }
        panic!("real painted overflow button did not emit: {candidates:?}");
    }
    fn layout_fixture(app:&mut App,win:iced::window::Id,custom:bool){
        let layout=if custom{json!({"split":"vertical","ratio":0.14000000059604645,"a":{"pane":"pages"},"b":{"split":"vertical","ratio":0.4585756063461304,"a":{"pane":"world"},"b":{"pane":"editor"}}})}
            else{json!({"split":"vertical","ratio":0.16,"a":{"pane":"pages"},"b":{"split":"vertical","ratio":0.72,"a":{"pane":"editor"},"b":{"pane":"world"}}})};
        app.settings.panel_layout=Some(layout.clone());app.panes=pane_grid::State::with_configuration(pane_layout_from_json(&layout).unwrap());
        app.pages_w=if custom{300.}else{220.};app.world_w=if custom{440.}else{360.};
        app.settings.pages_width=app.pages_w;app.settings.world_width=app.world_w;app.show_pages=true;app.show_world=true;
        let _=app.update(Message::WindowResized(win,1500.,800.));
    }
    fn origin(app:&App,width:f32,point:Point)->Point{
        let height=(app.tab_partition(width).hidden.len() as f32*46.).clamp(48.,(app.window_h-190.).clamp(120.,460.))+54.;
        Point::new((point.x-84.).clamp(0.,(app.window_w-384.).max(0.)),(point.y+18.).clamp(0.,(app.window_h-height-4.).max(0.)))
    }
    fn exercise_overflow(app:&mut App,win:iced::window::Id,ids:&mut Vec<i64>,label:&str)->(i64,Point,f32){
        let screen=Size::new(1500.,800.);let (point,width)=overflow_hit(app,screen);let part=app.tab_partition(width);
        assert_eq!(ids.len(),27);assert_eq!(part.visible.len(),3);assert_eq!(part.hidden.len(),24);assert!(part.visible.contains(&app.active_file().unwrap()));
        eprintln!("{label}: painted overflow ({:.1},{:.1}), actual strip width={width:.1}, visible={}, hidden={}",point.x,point.y,part.visible.len(),part.hidden.len());
        app.cursor_pos=(point.x,point.y);let _=app.update(Message::TabOverflowOpen(width));assert!(app.tab_overflow.is_some());assert_eq!(app.open_tabs,*ids);
        frame(app,&format!("navigation-overflow-{label}"),1500,800,1.);
        let first=part.hidden[0];let menu_origin=origin(app,width,point);
        // Locate actual popup close control, filtering out the header close
        // and any underlying buttons. Confirm it emits the exact hidden ID.
        let mut candidates=painted_quads(app,screen).into_iter().filter(|b|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1&&b.center_x()>menu_origin.x+300.&&b.center_x()<menu_origin.x+380.&&b.center_y()>menu_origin.y+45.&&b.center_y()<menu_origin.y+115.).collect::<Vec<_>>();
        candidates.sort_by(|a,b|a.y.total_cmp(&b.y));
        let close=candidates.into_iter().find_map(|r|click(app.main_view(),screen,r.center()).into_iter().find(|m|matches!(m,Message::CloseTab(id) if *id==first))).expect("actual first hidden close hitbox");
        let old_active=app.active_file();let _=app.update(close);ids.retain(|id|*id!=first);assert_eq!(app.open_tabs,*ids);assert_eq!(app.active_file(),old_active);assert!(app.tab_overflow.is_some());
        let target=app.tab_partition(width).hidden[0];let messages=click(app.main_view(),screen,Point::new(menu_origin.x+50.,menu_origin.y+65.));
        let select=messages.into_iter().find(|m|matches!(m,Message::SelectTab(_))).expect("actual hidden select click");assert!(matches!(select,Message::SelectTab(id) if id==target));
        let _=app.update(select);assert_eq!(app.active_file(),Some(target));assert_eq!(app.open_tabs,*ids);assert!(app.tab_partition(width).visible.contains(&target));assert!(app.tab_overflow.is_none());
        let _=app.update(Message::TabOverflowOpen(width));assert!(app.tab_overflow.is_some());let _=app.update(Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));assert!(app.tab_overflow.is_none());assert_eq!(app.open_tabs,*ids);
        let _=app.update(Message::TabOverflowOpen(width));let before=app.editor.document().to_html();
        let messages=click(app.main_view(),screen,Point::new(20.,300.));assert!(messages.iter().any(|m|matches!(m,Message::TabOverflowClose)));
        assert!(!messages.iter().any(|m|matches!(m,Message::TreeSelect(_)|Message::CloseTab(_)|Message::SelectTab(_))));
        let _=app.update(Message::TabOverflowClose);assert_eq!(app.editor.document().to_html(),before);assert_eq!(app.open_tabs,*ids);
        (first,point,width)
    }
    #[test]
    fn partition_preserves_order_capacity_active_and_never_uses_blank_pills_at_supported_widths(){
        let ids=(1..=27).collect::<Vec<i64>>();
        for w in [300.,350.,400.,500.,800.,1200.,5000.]{
            for active in ids.iter().copied(){
                let p=partition(&ids,Some(active),w);assert!(p.visible.contains(&active));assert!(p.visible.windows(2).all(|x|x[0]<x[1]));assert!(p.hidden.windows(2).all(|x|x[0]<x[1]));
                assert_eq!(p.visible.len()+p.hidden.len(),27);assert!(p.width>=TAB_MIN&&p.width<=TAB_MAX);
                assert!(p.visible.len() as f32*p.width+(p.visible.len().saturating_sub(1)) as f32*TAB_GAP+2.*TAB_PADDING+if p.hidden.is_empty(){0.}else{OVERFLOW_W+TAB_GAP}<=w+0.01);
                let mut joined=p.visible.clone();joined.extend(p.hidden);joined.sort();assert_eq!(joined,ids);
                assert!(!board_cards::clipped_label("Очень длинное название",p.width-42.,FONT_UI,false).is_empty());
            }
        }
    }

    #[test]
    fn actual_long_tabs_overflow_compact_distinguishable_scroll_exact_modes() {
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let d=tempfile::tempdir().unwrap();let path=d.path().join("long-tabs.nw");let db=ProjectDatabase::open(&path).unwrap();
        let folder=db.create_page(&"Длинная папка путешествий по островам ".repeat(9),PageKind::Folder,None).unwrap();
        let prefix="Очень длинное название рукописи о забытых приключениях капитана и его необыкновенных друзьях ".repeat(4);
        let mut groups=Vec::new();
        for kind in [RowKind::Page,RowKind::Space,RowKind::Map]{
            let mut ids=Vec::new();
            for n in 0..13{
                let title=if n==0{"Кратко".into()}else{format!("{prefix}{}",if n==12||n==2{"Бета"}else{"Альфа"})};
                let id=match kind{
                    RowKind::Page=>db.create_page(&title,PageKind::Page,Some(folder)).unwrap(),
                    RowKind::Space=>db.create_space_file_verified(Some(folder)).unwrap(),
                    RowKind::Map=>db.create_map_file_verified(Some(folder),None).unwrap().0,
                    _=>unreachable!(),
                };
                if kind==RowKind::Page {db.update_page(id,&PagePatch{content:Some(format!("<p>Точный текст {n}</p>")),..Default::default()}).unwrap();}
                else{db.update_page(id,&PagePatch{title:Some(title),..Default::default()}).unwrap();}
                ids.push(id);
            }
            groups.push((kind,ids));
        }
        let before=db.list_pages().unwrap();
        let(mut app,_)=App::new();app.settings.detached_panels.clear();app.settings.detached_group_open=false;app.settings.tools_position="top".into();
        app.open_path(path.clone());let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));layout_fixture(&mut app,win,false);
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let capture=|app:&App,tree:&mut Tree,stage:&str|{
            let e=app.main_view();tree.diff(e.as_widget());let mut r=software();let node=e.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();
            e.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
            let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                if let(Some(name),Some(bounds))=(name,t.visible_bounds()){labels.push((name,bounds*item.transformation()));}
            }}}
            if let Some(dir)=std::env::var_os("WW_LONG_TABS_FRAMES"){
                let mut pix=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
                skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);pix.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
            }
            labels
        };
        for (kind,ids) in groups {
            for id in &ids{let _=app.update(Message::SelectTab(*id));}
            assert_eq!(app.mode_kind(),kind);assert_eq!(app.active_file(),Some(*ids.last().unwrap()));
            for dark in [true,false]{
                let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                let label=format!("{kind:?}-{}",if dark{"dark"}else{"light"});
                let mut tree=Tree::new(app.main_view().as_widget());
                let (point,width)=overflow_hit(&app,size);let part=app.tab_partition(width);
                assert!(part.visible.contains(&app.active_file().unwrap()));
                let bar=capture(&app,&mut tree,&format!("{label}-strip"));
                let tab_labels=bar.iter().filter(|(s,r)|r.x>430.&&r.x<1100.&&r.y>35.&&r.y<102.&&(s.contains('…')||s.starts_with('#')||s.contains(" #")||s=="Кратко")).collect::<Vec<_>>();
                eprintln!("{label} strip: {tab_labels:?} partition width={} visible={:?}",part.width,part.visible);
                assert_eq!(tab_labels.len(),part.visible.len(),"{bar:?}");
                assert!(tab_labels.iter().any(|(s,_)|s.starts_with("Бета")||s.contains(" Бета")));
                assert_eq!(tab_labels.iter().map(|(s,_)|s.as_str()).collect::<HashSet<_>>().len(),tab_labels.len());
                app.cursor_pos=(point.x,point.y);let _=app.update(Message::TabOverflowOpen(width));
                assert!(app.tab_overflow.is_some());
                let popup=capture(&app,&mut tree,&format!("{label}-popup"));
                let _=app.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                capture(&app,&mut tree,&format!("{label}-popup-settled"));
                let origin=origin(&app,width,point);
                let items=popup.iter().filter(|(s,r)|r.x>origin.x&&r.x<origin.x+350.&&r.y>origin.y+40.&&r.y<origin.y+514.&&(s.starts_with("Очень")||s.starts_with("…")||s.starts_with('#'))).collect::<Vec<_>>();
                eprintln!("{label} popup origin={origin:?}, visible titles/breadcrumbs: {items:?}");
                assert!(items.len()>=8,"expected more visible compact rows");assert!(items.iter().all(|(_,r)|r.height<20.));
                {
                    let first=part.hidden[0];let old_active=app.active_file();
                    let (_,m)=crate::toolbar_dropdown::tests::locate(&app,&mut tree,size,false,
                        |r|r.x>origin.x+300.&&r.x<origin.x+380.&&r.y>origin.y+45.&&r.y<origin.y+110.,
                        |m|matches!(m,Message::CloseTab(id)if *id==first));
                    let _=app.update(m);assert!(!app.open_tabs.contains(&first));assert_eq!(app.active_file(),old_active);assert!(app.tab_overflow.is_some());
                    let last=*app.tab_partition(width).hidden.last().unwrap();
                    let mut e=app.main_view();tree.diff(e.as_widget());let r=software();let n=e.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let mut msgs=Vec::new();let mut shell=iced::advanced::Shell::new(&mut msgs);let mut cb=iced::advanced::clipboard::Null;
                    let wheel=Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:-100.}});
                    e.as_widget_mut().on_event(&mut tree,wheel,iced::advanced::Layout::new(&n),mouse::Cursor::Available(Point::new(origin.x+140.,origin.y+220.)),&r,&mut cb,&mut shell,&viewport);
                    drop(shell);drop(e);for m in msgs{let _=app.update(m);}
                    let scrolled=capture(&app,&mut tree,&format!("{label}-scroll"));
                    let suffix=format!("#{last}");
                    let target=scrolled.iter().find(|(s,r)|s.ends_with(&suffix)&&r.x>origin.x&&r.x<origin.x+350.&&r.y>origin.y+40.&&r.y<origin.y+514.).unwrap_or_else(||panic!("last row {last} after scroll: {scrolled:?}")).1.center();
                    let m=crate::toolbar_dropdown::tests::click(&app,&mut tree,size,target).into_iter().find(|m|matches!(m,Message::SelectTab(id)if *id==last)).expect("actual scroll selection");
                    let _=app.update(m);assert_eq!(app.active_file(),Some(last));assert!(app.tab_overflow.is_none());assert!(app.tab_partition(width).visible.contains(&last));
                    let _=app.update(Message::SelectTab(first));
                    // Actual visible tab close must target exactly the clicked
                    // nonactive tab, without switching the content underneath.
                    let nonactive=app.tab_partition(width).visible.iter().copied().find(|id|Some(*id)!=app.active_file()).unwrap();
                    let old_active=app.active_file();
                    // Responsive children are laid out during draw, not in
                    // the outer Layout tree; locate the actual painted tab
                    // border, then click its visible right-hand close button.
                    let tw=app.tab_partition(width).width;
                    let candidates=painted_quads(&app,size).into_iter().filter(|r|r.x>475.&&r.x<1100.&&r.y>65.&&r.y<102.&&(r.width-tw).abs()<0.2&&r.height>20.).collect::<Vec<_>>();
                    let m=candidates.iter().find_map(|r|click(app.main_view(),size,Point::new(r.x+r.width-13.,r.center_y())).into_iter().find(|m|matches!(m,Message::CloseTab(id)if *id==nonactive))).unwrap_or_else(||panic!("no actual tab close hitbox {candidates:?}"));
                    let _=app.update(m);assert!(!app.open_tabs.contains(&nonactive));assert_eq!(app.active_file(),old_active);
                    let _=app.update(Message::SelectTab(nonactive));
                    // Restore fixture sequence without changing any persisted row.
                    app.open_tabs.retain(|id|!ids.contains(id));
                    app.open_tabs.extend(ids.iter().copied());
                    let _=app.update(Message::SelectTab(*ids.last().unwrap()));
                }
                assert_eq!(db.list_pages().unwrap(),before);
            }
        }
        assert_eq!(ProjectDatabase::open(&path).unwrap().list_pages().unwrap(),before);set_dark_mode(false);
    }
    #[test]
    fn real_tab_overflow_and_duplicate_search_open_exact_ids_at_min_width(){
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        struct Restore(settings::Settings);impl Drop for Restore{fn drop(&mut self){self.0.save();set_dark_mode(self.0.dark);set_accents(&self.0);}}
        let _restore=Restore(settings::Settings::load());
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("navigation.nw");let db=ProjectDatabase::open(&path).unwrap();
        let folder_a=db.create_page("Архив Север",PageKind::Folder,None).unwrap();let folder_b=db.create_page("Архив Юг",PageKind::Folder,None).unwrap();
        let a=db.create_page("Легенда",PageKind::Page,Some(folder_a)).unwrap();let b=db.create_page("Легенда",PageKind::Page,Some(folder_b)).unwrap();
        db.update_page(a,&PagePatch{content:Some("<p>Северная легенда</p>".into()),..Default::default()}).unwrap();db.update_page(b,&PagePatch{content:Some("<p>Южная легенда</p>".into()),..Default::default()}).unwrap();
        let mut ids=vec![a,b];for n in 3..=27{ids.push(db.create_page(&format!("Глава {n:02} — очень длинное название без потери полного текста"),PageKind::Page,None).unwrap());}drop(db);
        let(mut app,_)=App::new();app.settings.detached_panels.clear();app.settings.detached_group_open=false;app.settings.tools_position="top".into();
        app.open_path(path);let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let _=app.update(Message::Tool(Tool::SetLight));layout_fixture(&mut app,win,false);
        for id in &ids{let _=app.update(Message::SelectTab(*id));}assert_eq!(app.open_tabs.len(),27);assert_eq!(app.open_tabs.iter().copied().collect::<HashSet<_>>(),ids.iter().copied().collect());assert_eq!(app.active_file(),ids.last().copied());ids=app.open_tabs.clone();
        frame(&app,"navigation-27-tabs-min",1500,800,1.);frame(&app,"navigation-27-tabs-min-dpi125",1500,800,1.25);
        let (first,ordinary_point,_width)=exercise_overflow(&mut app,win,&mut ids,"min");
        // Reopening the closed page appends it normally. Repeat with all 27
        // open in the exact custom Pages|World|Editor layout that previously
        // exposed the hardcoded test coordinate. This is actual UI, not a
        // change to app production behavior or a weaker assertion.
        let _=app.update(Message::SelectTab(first));ids.push(first);assert_eq!(app.open_tabs,ids);
        layout_fixture(&mut app,win,true);frame(&app,"navigation-27-tabs-custom-min",1500,800,1.);
        let (_,custom_point,custom_width)=exercise_overflow(&mut app,win,&mut ids,"custom-min");
        assert!((custom_point.x-ordinary_point.x).abs()>200.,"custom layout did not move the tab strip");
        let _=app.update(Message::TabOverflowOpen(custom_width));let _=app.update(Message::WindowResized(win,1920.,1080.));assert!(app.tab_overflow.is_none());assert_eq!(app.open_tabs,ids);
        // Restore ordinary pane orientation before targeted search clicks.
        layout_fixture(&mut app,win,false);let _=app.update(Message::WindowResized(win,1920.,1080.));
        let _=app.update(Message::Tool(Tool::SetDark));frame(&app,"navigation-26-tabs-wide-dark",1920,1080,1.);
        let _=app.update(Message::WindowResized(win,1500.,800.));let _=app.update(Message::TogglePageSearch);let _=app.update(Message::SearchInput("Легенда".into()));
        let matched=app.sidebar_rows();assert_eq!(matched.iter().map(|(_,r)|r.id).collect::<Vec<_>>(),vec![a,b]);let labels=parent_labels(&app.pages,matched.iter().map(|(_,r)|*r));assert_eq!(labels[&a],"Архив Север");assert_eq!(labels[&b],"Архив Юг");
        frame(&app,"navigation-search-duplicate-dark",1500,800,1.);let _=app.update(Message::Tool(Tool::SetLight));frame(&app,"navigation-search-duplicate-light",1500,800,1.);
        // Real two-line results are the two distinct 42px rows, not their
        // string labels. Click the second line of each and open exact ID.
        let size=Size::new(240.,800.);
        for (index,id) in [a,b].into_iter().enumerate(){
            let bounds={let e=app.sidebar();let r=software();let mut tree=Tree::new(e.as_widget());let node=e.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
                fn find(l:iced::advanced::Layout<'_>,out:&mut Vec<Rectangle>){let b=l.bounds();if (b.height-42.).abs()<0.1&&b.width>180.&&!out.iter().any(|r|(r.y-b.y).abs()<0.1){out.push(b);}for c in l.children(){find(c,out);}}
                let mut rows=vec![];find(iced::advanced::Layout::new(&node),&mut rows);rows.sort_by(|x,y|x.y.total_cmp(&y.y));assert_eq!(rows.len(),2,"{rows:?}");rows[index]};
            let messages=click(app.sidebar(),size,Point::new(bounds.x+80.,bounds.y+30.));
            let select=messages.into_iter().find(|m|matches!(m,Message::SearchResultSelect(_))).expect("actual search row click");assert!(matches!(&select,Message::SearchResultSelect(scope) if scope.row.id==id));
            let _=app.update(select);assert_eq!(app.active_file(),Some(id));assert!(app.editor.document().plain_text().contains(if index==0{"Северная"}else{"Южная"}));
        }
        let _=app.update(Message::TogglePageSearch);assert!(app.search.is_empty());
    }
}

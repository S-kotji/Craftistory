//! A quick selector is an Iced overlay of the real trigger, not a floating
//! dialog. Its geometry is remeasured from the current layout every frame.
use super::*;
use iced::advanced::{layout,renderer,widget::{self,Tree},Clipboard,Layout,Shell,Widget,Renderer as _};
use iced::advanced::overlay::{self,Overlay};
use iced::{event,mouse,Event,Length,Point,Rectangle,Size,Vector};

const GAP:f32=4.;
#[derive(Default)]
struct State {outside_pressed:bool,passive_outside:bool}
struct Anchor<'a>{trigger:Element<'a,Message>,popup:Option<Element<'a,Message>>,paint:popup_motion::Paint,close:Message,passive:bool,history_passthrough:bool}

pub(super) fn select<'a>(trigger:Element<'a,Message>,popup:Option<Element<'a,Message>>,width:f32,close:Message)->Element<'a,Message>{
    select_animated(trigger,popup.map(|body|(body,popup_motion::Paint::FULL)),width,close,false)
}
pub(super) fn select_animated<'a>(trigger:Element<'a,Message>,popup:Option<(Element<'a,Message>,popup_motion::Paint)>,width:f32,close:Message,history_passthrough:bool)->Element<'a,Message>{
    let paint=popup.as_ref().map(|(_,p)|*p).unwrap_or(popup_motion::Paint::FULL);
    let popup=popup.map(|(body,_)|container(scrollable(body).width(Length::Fill).height(Length::Shrink))
        .width(Length::Fixed(width)).padding(8).style(popup_box_style).into());
    Element::new(Anchor{trigger,popup,paint,close,passive:false,history_passthrough})
}
/// A nonmodal action adjacent to the drawing trigger: the canvas keeps
/// receiving input outside this button, including complete ink gestures.
pub(super) fn adjacent_action<'a>(trigger:Element<'a,Message>,body:Element<'a,Message>)->Element<'a,Message>{
    Element::new(Anchor{trigger,popup:Some(body),paint:popup_motion::Paint::FULL,close:Message::Noop,passive:true,history_passthrough:false})
}
impl Widget<Message,Theme,Renderer> for Anchor<'_>{
    fn tag(&self)->widget::tree::Tag{widget::tree::Tag::of::<State>()}
    fn state(&self)->widget::tree::State{widget::tree::State::new(State::default())}
    fn size(&self)->Size<Length>{self.trigger.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.trigger.as_widget().size_hint()}
    fn children(&self)->Vec<Tree>{std::iter::once(Tree::new(&self.trigger)).chain(self.popup.as_ref().map(Tree::new)).collect()}
    fn diff(&self,tree:&mut Tree){
        tree.children[0].diff(&self.trigger);
        if let Some(popup)=&self.popup {if tree.children.len()==1 {tree.children.push(Tree::new(popup));}else{tree.children[1].diff(popup);}}
        else{tree.children.truncate(1);*tree.state.downcast_mut::<State>()=State::default();}
        if !self.paint.interactive {*tree.state.downcast_mut::<State>()=State::default();}
    }
    fn layout(&self,tree:&mut Tree,renderer:&Renderer,limits:&layout::Limits)->layout::Node{self.trigger.as_widget().layout(&mut tree.children[0],renderer,limits)}
    fn draw(&self,tree:&Tree,r:&mut Renderer,theme:&Theme,style:&renderer::Style,l:Layout<'_>,cursor:mouse::Cursor,v:&Rectangle){self.trigger.as_widget().draw(&tree.children[0],r,theme,style,l,cursor,v)}
    fn operate(&self,tree:&mut Tree,l:Layout<'_>,r:&Renderer,op:&mut dyn widget::Operation){self.trigger.as_widget().operate(&mut tree.children[0],l,r,op)}
    fn on_event(&mut self,tree:&mut Tree,e:Event,l:Layout<'_>,cursor:mouse::Cursor,r:&Renderer,c:&mut dyn Clipboard,s:&mut Shell<'_,Message>,v:&Rectangle)->event::Status{
        self.trigger.as_widget_mut().on_event(&mut tree.children[0],e,l,cursor,r,c,s,v)
    }
    fn mouse_interaction(&self,tree:&Tree,l:Layout<'_>,cursor:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{
        self.trigger.as_widget().mouse_interaction(&tree.children[0],l,cursor,v,r)
    }
    fn overlay<'b>(&'b mut self,tree:&'b mut Tree,l:Layout<'_>,r:&Renderer,translation:Vector)->Option<overlay::Element<'b,Message,Theme,Renderer>>{
        if let Some(popup)=self.popup.as_mut(){
            let state=tree.state.downcast_mut::<State>();
            Some(overlay::Element::new(Box::new(Popup{body:popup,state:&mut tree.children[1],outside:&mut state.outside_pressed,passive_outside:&mut state.passive_outside,
                anchor:l.bounds()+translation,paint:self.paint,close:self.close.clone(),passive:self.passive,history_passthrough:self.history_passthrough})))
        }else{self.trigger.as_widget_mut().overlay(&mut tree.children[0],l,r,translation)}
    }
}
struct Popup<'a,'b>{body:&'a mut Element<'b,Message>,state:&'a mut Tree,outside:&'a mut bool,passive_outside:&'a mut bool,anchor:Rectangle,paint:popup_motion::Paint,close:Message,passive:bool,history_passthrough:bool}
impl Overlay<Message,Theme,Renderer> for Popup<'_,'_>{
    fn layout(&mut self,r:&Renderer,host:Size)->layout::Node{
        let above=(self.anchor.y-GAP).max(0.);
        let below=(host.height-self.anchor.y-self.anchor.height-GAP).max(0.);
        let height=above.max(below).min(host.height);
        let node=self.body.as_widget().layout(self.state,r,&layout::Limits::new(Size::ZERO,Size::new(host.width,height)));
        let size=node.size();
        let y=if size.height<=below+0.01{self.anchor.y+self.anchor.height+GAP}else{self.anchor.y-GAP-size.height};
        let x=if self.passive {self.anchor.x+self.anchor.width-size.width}else{self.anchor.x};
        let x=x.clamp(0.,(host.width-size.width).max(0.));
        node.move_to(Point::new(x,y.clamp(0.,(host.height-size.height).max(0.))))
    }
    fn draw(&self,r:&mut Renderer,theme:&Theme,style:&renderer::Style,l:Layout<'_>,cursor:mouse::Cursor){
        if self.paint.interactive{
            self.body.as_widget().draw(self.state,r,theme,style,l,cursor,&l.bounds());
            self.paint.veil_from(r,l.bounds(),&l.bounds(),if l.bounds().y<self.anchor.y{popup_motion::RevealEdge::Bottom}else{popup_motion::RevealEdge::Top});
            return;
        }
        let clip=self.paint.clip(l.bounds(),l.bounds().y<self.anchor.y);
        let cursor=if self.paint.interactive{cursor}else{mouse::Cursor::Unavailable};
        if clip.height>0.{r.with_layer(clip,|r|self.body.as_widget().draw(self.state,r,theme,style,l,cursor,&clip));}
    }
    fn operate(&mut self,l:Layout<'_>,r:&Renderer,op:&mut dyn widget::Operation){if self.paint.interactive{self.body.as_widget().operate(self.state,l,r,op);}}
    fn on_event(&mut self,e:Event,l:Layout<'_>,cursor:mouse::Cursor,r:&Renderer,c:&mut dyn Clipboard,s:&mut Shell<'_,Message>)->event::Status{
        if !self.paint.interactive{return event::Status::Ignored;}
        let b=l.bounds();
        if self.passive {
            // A gesture belongs to the surface where it began. Crossing the
            // strip must not steal an active manuscript/map ink stroke.
            let inside=cursor.is_over(b);
            match &e{
                Event::Mouse(mouse::Event::ButtonPressed(_))=>{
                    if *self.passive_outside||*self.outside{return if *self.outside{event::Status::Captured}else{event::Status::Ignored};}
                    *self.passive_outside=!inside;
                    *self.outside=inside;
                    if !inside{return event::Status::Ignored;}
                }
                Event::Mouse(mouse::Event::ButtonReleased(_)|mouse::Event::CursorLeft)=>{
                    if *self.passive_outside{*self.passive_outside=false;return event::Status::Ignored;}
                    if !*self.outside{return event::Status::Ignored;}
                    *self.outside=false;
                    self.body.as_widget_mut().on_event(self.state,e,l,cursor,r,c,s,&b);
                    return event::Status::Captured;
                }
                Event::Window(iced::window::Event::Unfocused)=>{
                    *self.outside=false;*self.passive_outside=false;return event::Status::Ignored;
                }
                Event::Mouse(_) if *self.passive_outside=>return event::Status::Ignored,
                Event::Mouse(_) if !inside&&!*self.outside=>return event::Status::Ignored,
                Event::Mouse(_)=>{},
                _=>return event::Status::Ignored,
            }
            self.body.as_widget_mut().on_event(self.state,e,l,cursor,r,c,s,&b);
            return event::Status::Captured;
        }
        // Capture the complete outside mouse gesture so its release cannot
        // activate the canvas or another toolbar button after closing.
        match &e{
            Event::Keyboard(keyboard::Event::KeyPressed{key:Key::Named(Named::Escape),..}) | Event::Window(iced::window::Event::Unfocused)=>{
                *self.outside=false;s.publish(self.close.clone());return event::Status::Captured;
            }
            Event::Mouse(mouse::Event::ButtonPressed(_)) if !cursor.is_over(b)=>{*self.outside=true;return event::Status::Captured;}
            Event::Mouse(mouse::Event::ButtonReleased(_)) if *self.outside=>{*self.outside=false;s.publish(self.close.clone());return event::Status::Captured;}
            Event::Mouse(mouse::Event::CursorLeft) if *self.outside=>{*self.outside=false;s.publish(self.close.clone());return event::Status::Captured;}
            Event::Touch(iced::touch::Event::FingerPressed{position,..}) if !b.contains(*position)=>{*self.outside=true;return event::Status::Captured;}
            Event::Touch(iced::touch::Event::FingerLifted{..}|iced::touch::Event::FingerLost{..}) if *self.outside=>{*self.outside=false;s.publish(self.close.clone());return event::Status::Captured;}
            _=>{}
        }
        if *self.outside{return event::Status::Captured;}
        let input=matches!(&e,Event::Mouse(_)|Event::Keyboard(_)|Event::Touch(_));
        // A drawing palette may leave history shortcuts to the workspace,
        // but only if the focused child did not consume the native key.
        let ink_history=self.history_passthrough&&matches!(&e,
            Event::Keyboard(keyboard::Event::KeyPressed{physical_key,modifiers,..})
                if (modifiers.command()||modifiers.control())&&!modifiers.alt()
                    && matches!(latin_from_physical(physical_key),Some("z"|"y")));
        let status=self.body.as_widget_mut().on_event(self.state,e,l,cursor,r,c,s,&b);
        if ink_history&&status==event::Status::Ignored{return status;}
        if input{event::Status::Captured}else{status}
    }
    fn mouse_interaction(&self,l:Layout<'_>,cursor:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{if self.paint.interactive&&!(self.passive&&*self.passive_outside){self.body.as_widget().mouse_interaction(self.state,l,cursor,v,r)}else{mouse::Interaction::None}}
    fn is_over(&self,l:Layout<'_>,_:&Renderer,p:Point)->bool{// Iced computes the base cursor *after* processing its entire
        // overlay event batch. A passive strip must not mask that cursor:
        // captured events already prevent click-through, ignored events
        // (including a crossing stroke release) must retain their coordinates.
        self.paint.interactive&&!self.passive&&l.bounds().contains(p)}
    fn overlay<'c>(&'c mut self,l:Layout<'_>,r:&Renderer)->Option<overlay::Element<'c,Message,Theme,Renderer>>{
        if self.paint.interactive{self.body.as_widget_mut().overlay(self.state,l,r,Vector::ZERO)}else{None}
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use iced::widget::column;
    fn software()->Renderer{Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)))}
    fn send(app:&mut App,m:Message){let _=app.update(m);}
    fn rects(l:Layout<'_>,out:&mut Vec<Rectangle>){out.push(l.bounds());for c in l.children(){rects(c,out);}}
    pub(crate) fn geometry(app:&App,tree:&mut Tree,size:Size)->(Vec<Rectangle>,Vec<Rectangle>){
        let mut el=app.main_view();tree.diff(el.as_widget());let r=software();let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let mut base=vec![];let mut over=vec![];
        rects(Layout::new(&n),&mut base);
        if let Some(mut o)=el.as_widget_mut().overlay(tree,Layout::new(&n),&r,Vector::ZERO){let n=o.layout(&r,size);rects(Layout::new(&n),&mut over);}
        (base,over)
    }
    fn event_at(app:&App,tree:&mut Tree,size:Size,point:Point,e:Event)->(event::Status,Vec<Message>){
        let mut el=app.main_view();tree.diff(el.as_widget());let r=software();let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let mut msgs=vec![];let mut shell=Shell::new(&mut msgs);let mut cb=iced::advanced::clipboard::Null;
        let status=if let Some(mut o)=el.as_widget_mut().overlay(tree,Layout::new(&n),&r,Vector::ZERO){let n=o.layout(&r,size);o.on_event(e.clone(),Layout::new(&n),mouse::Cursor::Available(point),&r,&mut cb,&mut shell)}else{event::Status::Ignored};
        let status=if status==event::Status::Ignored{el.as_widget_mut().on_event(tree,e,Layout::new(&n),mouse::Cursor::Available(point),&r,&mut cb,&mut shell,&Rectangle::with_size(size))}else{status};drop(shell);(status,msgs)
    }
    pub(crate) fn actual_history_key(app:&mut App,tree:&mut Tree,size:Size,win:iced::window::Id,
        physical:keyboard::key::Code,letter:&str,modifiers:Modifiers){
        let key=Key::Character(letter.into());
        let event=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,
            physical_key:keyboard::key::Physical::Code(physical),location:keyboard::Location::Standard,
            modifiers,text:None});
        let (status,messages)=event_at(app,tree,size,Point::new(size.width*0.5,size.height*0.5),event.clone());
        assert_eq!(status,event::Status::Ignored,"unfocused native history key must reach application");
        assert!(messages.is_empty(),"key was consumed twice: {messages:?}");
        let m=App::keyboard_message(&event,status,win).expect("native keyboard relay");
        let _=app.update(m);
        assert!(App::keyboard_message(&event,event::Status::Captured,win).is_none(),"focused input retains its key");
    }
    pub(crate) fn click(app:&App,tree:&mut Tree,size:Size,point:Point)->Vec<Message>{
        let mut msgs=event_at(app,tree,size,point,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))).1;
        msgs.extend(event_at(app,tree,size,point,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))).1);msgs
    }
    pub(crate) fn locate(app:&App,tree:&mut Tree,size:Size,in_overlay:bool,filter:impl Fn(Rectangle)->bool,chosen:impl Fn(&Message)->bool)->(Rectangle,Message){
        let(base,over)=geometry(app,tree,size);let boxes=if in_overlay{over}else{base};let mut seen=vec![];
        for b in boxes.into_iter().filter(|b|filter(*b)){
            let at=b.center();if seen.contains(&at){continue;}seen.push(at);
            let mut probe=Tree::empty();let msgs=click(app,&mut probe,size,at);
            if let Some(m)=msgs.into_iter().find(|m|chosen(m)){return(b,m);}
        }
        panic!("no real message for requested control, candidates {:?}",seen)
    }
    fn panel(app:&App,tree:&mut Tree,size:Size,width:f32)->Rectangle{
        let(_,over)=geometry(app,tree,size);
        let b=over.into_iter().find(|b|(b.width-width).abs()<0.2&&b.height>100.&&b.height<size.height).expect("actual popup measured rectangle");
        assert!(b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width+0.1&&b.y+b.height<=size.height+0.1,"outside viewport {b:?}");b
    }
    pub(crate) fn raster(app:&App,tree:&mut Tree,size:Size,scale:f64)->tiny_skia::Pixmap{
        let mut el=app.main_view();tree.diff(el.as_widget());let mut r=software();let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};let v=Rectangle::with_size(size);
        el.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&n),mouse::Cursor::Unavailable,&v);
        if let Some(mut o)=el.as_widget_mut().overlay(tree,Layout::new(&n),&r,Vector::ZERO){let n=o.layout(&r,size);let l=Layout::new(&n);r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,mouse::Cursor::Unavailable));}
        let Renderer::Secondary(mut skia)=r else{panic!()};let(w,h)=((size.width as f64*scale)as u32,(size.height as f64*scale)as u32);let mut p=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),scale);
        skia.draw::<&str>(&mut p.as_mut(),&mut mask,&physical,&[v],palette.background.base.color,&[]);p
    }
    pub(crate) fn frame(app:&App,tree:&mut Tree,size:Size,scale:f64,name:&str){
        let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR")else{return;};
        raster(app,tree,size,scale).save_png(PathBuf::from(dir).join(format!("{name}.png"))).unwrap();
    }
    // The full Russian label must be visible, not merely present in the
    // element tree. At minimum window size measure actual shaped runs and
    // visible paint bounds in the same live anchored overlay that receives
    // mouse events. Check both workspaces, all docking alignments/themes.
    #[test]
    fn actual_drawing_finish_label_is_fully_painted_and_clickable() {
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        const LABEL:&str="Закончить рисование";
        use iced::advanced::graphics::text::Paragraph;
        use iced::advanced::text::{LineHeight,Paragraph as _,Shaping,Text,Wrapping};
        // Cluster indices in Basic shaping restart within words in this
        // renderer, so compare full glyph count and measured run width
        // to an unbounded same-font reference (not UTF-8/cluster indices).
        let reference=Paragraph::with_text(Text{content:LABEL,bounds:Size::INFINITY,
            size:iced::Pixels(FONT_UI),line_height:LineHeight::default(),font:iced::Font::DEFAULT,
            horizontal_alignment:iced::alignment::Horizontal::Left,vertical_alignment:iced::alignment::Vertical::Top,
            shaping:Shaping::Basic,wrapping:Wrapping::None});
        let run=reference.buffer().layout_runs().next().unwrap();
        let expected_glyphs=run.glyphs.len();
        let expected_width=run.line_w;
        assert!(expected_glyphs>=18&&expected_width>130.);
        let td=tempfile::tempdir().unwrap();
        settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("finish-label.nw");
            let db=ProjectDatabase::open(&path).unwrap();
            let page=db.create_page("Глава",PageKind::Page,None).unwrap();
            db.update_page(page,&PagePatch{content:Some("<p>Тест</p>".into()),..Default::default()}).unwrap();
            let(mapfile,_)=db.create_map_file_verified(None,Some(MapData::default().to_value())).unwrap();drop(db);
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);
            app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
            let mut violations=vec![];
            for surface in [TabKind::Editor,TabKind::Map] {
                send(&mut app,Message::SelectTab(if surface==TabKind::Editor{page}else{mapfile}));
                assert_eq!(app.active_tab(),surface);
                for dark in [false,true] {
                    send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                    for align in [settings::ToolbarAlignment::Center,settings::ToolbarAlignment::Left,settings::ToolbarAlignment::Right] {
                        send(&mut app,Message::SetToolbarAlignment(align));
                        let mut tree=Tree::empty();
                        let is_editor=surface==TabKind::Editor;
                        let(_,start)=locate(&app,&mut tree,size,false,
                            |b|(b.width-48.).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,
                            |m|if is_editor{matches!(m,Message::Ink(ink_annotations::Action::PanelToggle))}else{matches!(m,Message::MapBrushPalette)});
                        send(&mut app,start);
                        let finish_action=|m:&Message|if is_editor{matches!(m,Message::Ink(ink_annotations::Action::FinishDrawing))}
                            else{matches!(m,Message::MapScopedAction{action,..} if matches!(action.as_ref(),Message::Tool(Tool::MapSelect)))};
                        let (finish,action)=locate(&app,&mut tree,size,true,|b|b.width>=150.&&(b.height-TOOL_BTN).abs()<0.1,finish_action);
                        let (tool,_)=locate(&app,&mut tree,size,true,|b|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,
                            |m|if is_editor{matches!(m,Message::Ink(ink_annotations::Action::AdjacentTool{..}))}
                                else{matches!(m,Message::MapScopedAction{action,..} if matches!(action.as_ref(),Message::MapAdjacentTool(_)))});
                        assert!(tool.y+tool.height<=finish.y+0.1);
                        assert!(finish.x>=0.&&finish.y>=0.&&finish.x+finish.width<=size.width&&finish.y+finish.height<=size.height);
                        let result={
                            let mut el=app.main_view();tree.diff(el.as_widget());
                            let mut r=software();let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
                            let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
                            if let Some(mut o)=el.as_widget_mut().overlay(&mut tree,Layout::new(&n),&r,Vector::ZERO){
                                let on=o.layout(&r,size);let l=Layout::new(&on);
                                r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,mouse::Cursor::Unavailable));
                            }
                            let Renderer::Secondary(mut skia)=r else{panic!()};
                            skia.layers().iter().flat_map(|layer|&layer.text).find_map(|item|item.as_slice().iter().find_map(|t|{
                                let RenderedText::Paragraph{paragraph,..}=t else{return None};
                                let p=paragraph.upgrade()?;
                                if p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")!=LABEL{return None;}
                                let runs=p.buffer().layout_runs().collect::<Vec<_>>();
                                let glyph_count=runs.iter().map(|r|r.glyphs.len()).sum::<usize>();
                                let width=runs.iter().map(|r|r.line_w).fold(0.,f32::max);
                                let visible=t.visible_bounds()?*item.transformation();
                                Some((runs.len(),glyph_count,width,visible))
                            }))
                        };
                        let good=result.is_some_and(|(count,glyphs,width,b)|count==1&&glyphs==expected_glyphs&&(width-expected_width).abs()<0.5
                            &&width<=b.width+0.5&&b.x>=finish.x&&b.y>=finish.y
                            &&b.x+b.width<=finish.x+finish.width+0.5&&b.y+b.height<=finish.y+finish.height+0.5);
                        eprintln!("{surface:?} dark={dark} align={align:?}: finish={finish:?}, label={result:?}, reference glyphs={expected_glyphs}, width={expected_width}");
                        if !good{violations.push(format!("{surface:?} dark={dark} {align:?}: {result:?}"));}
                        if align==settings::ToolbarAlignment::Center{
                            frame(&app,&mut tree,size,1.,&format!("finish-{surface:?}-dark{dark}"));
                        }
                        send(&mut app,action);
                        assert!(!app.ink.mode()&&!app.map_drawing_mode);
                    }
                }
            }
            assert!(violations.is_empty(),"clipped drawing label: {violations:?}");
        });
    }
    #[test]
    fn actual_quick_selectors_anchor_and_preserve_colors_mouse_dpi_no_clickthrough(){
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("QA dropdown.nw");let db=ProjectDatabase::open(&path).unwrap();let page=db.create_page("Рукопись",PageKind::Page,None).unwrap();db.update_page(page,&PagePatch{content:Some("<p>Проверка цвета</p>".into()),..Default::default()}).unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetLight));
            let mut tree=Tree::empty();let narrow=|b:Rectangle|(b.width-48.).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2;
            let swatch=|b:Rectangle|(b.width-24.).abs()<0.2&&(b.height-24.).abs()<0.2;
            app.editor.set_cursor(EditorPosition{block:0,offset:0},false);app.editor.set_cursor(EditorPosition{block:0,offset:4},true);
            let selection=app.editor.selection_range();let before=geometry(&app,&mut tree,size).0;
            let (anchor,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::ColorWindow(true)));send(&mut app,m);
            assert_eq!(geometry(&app,&mut tree,size).0,before);let pop=panel(&app,&mut tree,size,240.);
            assert!((pop.y-anchor.y-anchor.height-GAP).abs()<0.2,"top {anchor:?} -> {pop:?}");
            assert_eq!(app.editor.selection_range(),selection);
            for scale in [1.,1.25,2.]{frame(&app,&mut tree,size,scale,&format!("editor-color-{}",(scale*100.)as u32));}
            let(_,m)=locate(&app,&mut tree,size,true,swatch,|m|matches!(m,Message::ColorSet(Some(s)) if s=="#2e7d32"));send(&mut app,m);
            assert!(app.editor.document().to_html().to_lowercase().contains("#2e7d32"));
            let outside=Point::new(80.,600.);let(s,ms)=event_at(&app,&mut tree,size,outside,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));assert_eq!(s,event::Status::Captured);assert!(ms.is_empty());
            let(s,ms)=event_at(&app,&mut tree,size,outside,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));assert_eq!(s,event::Status::Captured);assert!(ms.iter().all(|m|matches!(m,Message::ColorWindow(false))));for m in ms{send(&mut app,m);}assert!(!app.color_window);
            // Same actual text selector at bottom opens upward.
            send(&mut app,Message::SetToolPosition("bottom".into()));let (anchor,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::ColorWindow(true)));send(&mut app,m);let p=panel(&app,&mut tree,size,240.);
            assert!((p.y+p.height+GAP-anchor.y).abs()<0.2,"bottom {anchor:?} -> {p:?}");frame(&app,&mut tree,size,1.,"editor-color-bottom");
            send(&mut app,Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));assert!(!app.color_window);
            send(&mut app,Message::SetToolPosition("top".into()));send(&mut app,Message::Tab(TabKind::Map));
            let(_,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::MapBrushPalette));send(&mut app,m);assert!(app.map_drawing_mode&&!app.color_window);let before=geometry(&app,&mut tree,size).0;
            // Use the actually clicked live drawing trigger, rather than the
            // pre-drawing layout, and require no base geometry change on open.
            let(anchor,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::MapBrushPalette));send(&mut app,m);assert!(app.map_studio.brush_palette_open);
            let p=panel(&app,&mut tree,size,240.);assert!((p.y-anchor.y-anchor.height-GAP).abs()<0.2,"actual map anchor {anchor:?} -> {p:?}");assert_eq!(geometry(&app,&mut tree,size).0,before);
            frame(&app,&mut tree,size,1.,"map-palette-light");let(_,m)=locate(&app,&mut tree,size,true,swatch,|m|matches!(m,Message::ColorSet(Some(s)) if s=="#3975b7"));send(&mut app,m);assert_eq!(app.map_studio.brush_color(),"#3975b7");
            let old=app.map.drawings.clone();let outside=Point::new(800.,650.);for m in click(&app,&mut tree,size,outside){assert!(matches!(m,Message::ColorWindow(false)));send(&mut app,m);}assert_eq!(app.map.drawings,old);assert!(app.map_drawing_mode&&!app.color_window);
            let from=Point::new(650.,500.);let to=Point::new(690.,545.);let mut emitted=vec![];
            for (p,e) in [(from,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))),(to,Event::Mouse(mouse::Event::CursorMoved{position:to})),(to,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)))] {
                for m in event_at(&app,&mut tree,size,p,e).1 {emitted.push(format!("{m:?}"));send(&mut app,m);}
            }
            assert_eq!(app.map.drawings.len(),old.len()+1,"actual map draw {emitted:?}");assert_eq!(app.map.drawings.last().unwrap().get("color").unwrap().as_str(),Some("#3975b7"));
            send(&mut app,Message::Tool(Tool::SetDark));assert_eq!(app.map_studio.brush_color(),"#3975b7");let(_,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::MapBrushPalette));send(&mut app,m);frame(&app,&mut tree,size,1.,"map-palette-dark");
            let eraser_choice=|b:Rectangle|(b.height-TOOL_BTN).abs()<0.2&&b.width>100.;
            let(_,stale)=locate(&app,&mut tree,size,true,eraser_choice,|m|matches!(m,Message::MapEraserToggle));
            let drawings=app.map.drawings.clone();
            send(&mut app,Message::ColorWindow(false));send(&mut app,stale);
            assert!(app.map_drawing_mode&&!app.map_studio.erasing&&!app.color_window,"closed palette action must be inert");
            let(_,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::MapBrushPalette));send(&mut app,m);
            let(_,m)=locate(&app,&mut tree,size,true,eraser_choice,|m|matches!(m,Message::MapEraserToggle));send(&mut app,m);
            assert!(app.map_studio.erasing&&app.map_drawing_mode&&!app.color_window&&!app.map_studio.brush_palette_open);
            assert_eq!(app.map.drawings,drawings,"selecting eraser is not erasing");
            let(_,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::MapBrushPalette));send(&mut app,m);
            assert!(app.map_drawing_mode&&!app.map_studio.erasing&&!app.color_window);
            assert_eq!(app.map_studio.brush_color(),"#3975b7");
            assert_eq!(app.map.drawings,drawings);
            // Open View and its custom accent button through actual hitboxes.
            let(_,m)=locate(&app,&mut tree,size,false,|b|b.y<34.&&b.x<400.&&b.width>=20.&&b.width<140.&&b.height>=14.,|m|matches!(m,Message::ToggleMenu(Menu::View)));send(&mut app,m);
            let(a,m)=locate(&app,&mut tree,size,false,|b|(b.width-28.).abs()<0.2&&(b.height-28.).abs()<0.2,|m|matches!(m,Message::AccentWindow));send(&mut app,m);assert!(app.color_accent&&app.menu_open==Some(Menu::View));
            let p=panel(&app,&mut tree,size,240.);assert!((p.y-a.y-a.height-GAP).abs()<0.2 || (p.y+p.height+GAP-a.y).abs()<0.2);frame(&app,&mut tree,size,1.,"view-accent-dropdown");
            let(_,m)=locate(&app,&mut tree,size,true,swatch,|m|matches!(m,Message::ColorSet(Some(s)) if s=="#5e35b1"));send(&mut app,m);assert_eq!(app.settings.active_accent(),0x5e35b1);assert_eq!(app.map_studio.brush_color(),"#3975b7");
            for m in click(&app,&mut tree,size,Point::new(1400.,700.)){assert!(matches!(m,Message::ColorWindow(false)));send(&mut app,m);}assert!(app.menu_open.is_none()&&!app.color_window);assert_eq!(app.map.drawings.last().unwrap().get("color").unwrap().as_str(),Some("#3975b7"));
        });
    }
    #[test]
    fn actual_dropdown_open_middle_close_has_stable_layout_and_no_stale_actions(){
        let td=tempfile::tempdir().unwrap();
        settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("motion.nw");let db=ProjectDatabase::open(&path).unwrap();db.create_page("Навигация",PageKind::Page,None).unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
            let mut tree=Tree::empty();let narrow=|b:Rectangle|(b.width-48.).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2;
            let(before,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::ColorWindow(true)));send(&mut app,m);
            let start=Instant::now();
            let paint=app.popup_motion.quick_paint(popup_motion::Quick::TextColor,true).unwrap();assert!(paint.interactive&&paint.fraction<0.1);
            let full=geometry(&app,&mut tree,size);let popup=panel(&app,&mut tree,size,240.);
            let opening=raster(&app,&mut tree,size,1.);frame(&app,&mut tree,size,1.,"quick-opening");
            send(&mut app,Message::PopupMotionTick(start+Duration::from_millis(70)));
            let paint=app.popup_motion.quick_paint(popup_motion::Quick::TextColor,true).unwrap();assert!(paint.fraction>0.&&paint.fraction<1.);
            assert_eq!(geometry(&app,&mut tree,size),full);let middle=raster(&app,&mut tree,size,1.);frame(&app,&mut tree,size,1.,"quick-middle");
            send(&mut app,Message::PopupMotionTick(start+Duration::from_millis(220)));
            let final_frame=raster(&app,&mut tree,size,1.);frame(&app,&mut tree,size,1.,"quick-full");
            let changed=|a:&tiny_skia::Pixmap,b:&tiny_skia::Pixmap,top:f32,bottom:f32|{
                let mut n=0;for y in (popup.y+top*popup.height).ceil() as u32..(popup.y+bottom*popup.height).floor() as u32{
                    for x in (popup.x+2.).ceil() as u32..(popup.x+popup.width-2.).floor() as u32{
                        if a.pixel(x,y)!=b.pixel(x,y){n+=1;}
                    }
                } n
            };
            let initial_top=changed(&opening,&final_frame,0.05,0.35);
            let initial_bottom=changed(&opening,&final_frame,0.65,0.95);
            assert!(initial_top>100 && initial_bottom>100,"opening must be visibly distinct: {initial_top}/{initial_bottom}");
            assert!(changed(&middle,&final_frame,0.05,0.35)<initial_top/4,"revealed top portion should be normal");
            assert!(changed(&middle,&final_frame,0.65,0.95)>100,"bottom remains in animation");
            let swatch=|b:Rectangle|(b.width-24.).abs()<0.2&&(b.height-24.).abs()<0.2;
            let(target,m)=locate(&app,&mut tree,size,true,swatch,|m|matches!(m,Message::ColorSet(Some(s)) if s=="#2e7d32"));send(&mut app,m);
            send(&mut app,Message::PopupMotionTick(start+Duration::from_millis(220)));assert_eq!(geometry(&app,&mut tree,size),full);
            // Real outside click closes the logic immediately, even while the
            // closing ghost is still painted. Old controls have no input.
            for m in click(&app,&mut tree,size,Point::new(80.,600.)){send(&mut app,m);}
            assert!(!app.color_window);
            let ghost=app.popup_motion.quick_paint(popup_motion::Quick::TextColor,false).unwrap();assert!(!ghost.interactive);
            let msgs=click(&app,&mut tree,size,target.center());assert!(!msgs.iter().any(|m|matches!(m,Message::ColorSet(..))));
            frame(&app,&mut tree,size,1.,"quick-closing");
            send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_millis(200)));
            assert!(!app.popup_motion.active());assert!(!geometry(&app,&mut tree,size).1.iter().any(|b|(b.width-240.).abs()<0.2&&b.height>100.),"closed palette must be absent; unrelated tooltips may remain");
            let(after,_)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::ColorWindow(true)));assert_eq!(before,after);
        });
    }
    #[test]
    fn quick_overlay_corner_and_small_host_measurement(){
        let renderer=software();let host=Size::new(420.,260.);
        let body=column![text("Строка 1"),text("Строка 2"),text("Строка 3"),text("Строка 4"),text("Строка 5"),text("Строка 6"),text_btn("Последняя кнопка",Message::Noop)].spacing(8);
        let trigger:Element<'_,Message>=text_btn("Цвет",Message::Noop).width(Length::Fixed(28.)).height(Length::Fixed(28.)).into();
        let mut el:Element<'_,Message>=container(select(trigger,Some(body.into()),240.,Message::ColorWindow(false)))
            .padding(iced::Padding{left:host.width-30.,top:host.height-30.,right:0.,bottom:0.}).width(Length::Fill).height(Length::Fill).into();
        let mut tree=Tree::new(el.as_widget());let n=el.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(host,host));
        let mut overlay=el.as_widget_mut().overlay(&mut tree,Layout::new(&n),&renderer,Vector::ZERO).unwrap();let node=overlay.layout(&renderer,host);let mut boxes=vec![];rects(Layout::new(&node),&mut boxes);
        let p=boxes.into_iter().find(|r|(r.width-240.).abs()<0.1&&r.height>0.).unwrap();assert!((p.x+p.width-host.width).abs()<0.1);assert!((p.y+p.height+GAP-(host.height-30.)).abs()<0.1);assert!(p.y>=0.);
    }

}

#[cfg(test)]
#[test]
fn view_alignment_is_persisted_and_real_editor_controls_move_with_guide() {
    use settings::ToolbarAlignment::{Left,Center,Right};
    let temp=tempfile::tempdir().unwrap();
    settings::with_test_file(temp.path().join("settings.json"),||{
        let path=temp.path().join("Alignment.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        db.update_page(chapter,&PagePatch{content:Some("<p>Тест</p>".into()),..Default::default()}).unwrap();
        let(mut app,_)=App::new();
        app.open_path(path);
        let win=app.main_window_opening.unwrap();
        let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1920.,900.);
        let _=app.update(Message::WindowResized(win,size.width,size.height));
        app.show_pages=false; app.show_world=false;
        let mut positions=vec![];
        for alignment in [Left,Center,Right]{
            let mut tree=Tree::empty();
            let(_,view)=tests::locate(&app,&mut tree,size,false,|b|b.y<MENU_BAR_H,|m|matches!(m,Message::ToggleMenu(Menu::View)));
            let _=app.update(view);
            // View is a top-level Stack menu, unlike a true anchored
            // dropdown. Its selectable rows are in the base widget tree.
            let(_,select)=tests::locate(&app,&mut tree,size,false,|b|b.height>15.&&b.y>=MENU_BAR_H,|m|matches!(m,Message::SetToolbarAlignment(a) if *a==alignment));
            let _=app.update(select);
            assert_eq!(settings::Settings::load().toolbar_alignment,alignment);
            let (bold,_)=tests::locate(&app,&mut tree,size,false,|b|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,|m|matches!(m,Message::Tool(Tool::Bold)));
            let (guide,_)=tests::locate(&app,&mut tree,size,false,|b|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,|m|matches!(m,Message::ToolGuideToggle));
            assert!((bold.center_y()-guide.center_y()).abs()<0.1);
            if alignment==Right {assert!(guide.x<bold.x);} else {assert!(guide.x>bold.x);}
            positions.push(bold.x);
            tests::frame(&app,&mut tree,size,1.,alignment.key());
        }
        assert!(positions[0]<positions[1]&&positions[1]<positions[2],"{positions:?}");
    });
}

/// Keep Iced's native PickList keyboard, option selection, hover and overlay
/// positioning. Live overlay controls appear progressively from the trigger edge.
/// State lives in the widget tree; a closed list has no animation or timer.
pub(super) fn animate_pick<'a>(child:impl Into<Element<'a,Message>>)->Element<'a,Message>{
    Element::new(AnimatedPick{child:child.into()})
}
struct AnimatedPick<'a>{child:Element<'a,Message>}
#[derive(Default)]
struct PickMotion{start:std::cell::Cell<Option<Instant>>}
impl Widget<Message,Theme,Renderer> for AnimatedPick<'_>{
    fn tag(&self)->widget::tree::Tag{widget::tree::Tag::of::<PickMotion>()}
    fn state(&self)->widget::tree::State{widget::tree::State::new(PickMotion::default())}
    fn size(&self)->Size<Length>{self.child.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.child.as_widget().size_hint()}
    fn children(&self)->Vec<Tree>{vec![Tree::new(&self.child)]}
    fn diff(&self,t:&mut Tree){t.children[0].diff(&self.child);}
    fn layout(&self,t:&mut Tree,r:&Renderer,l:&layout::Limits)->layout::Node{self.child.as_widget().layout(&mut t.children[0],r,l)}
    fn draw(&self,t:&Tree,r:&mut Renderer,theme:&Theme,style:&renderer::Style,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle){self.child.as_widget().draw(&t.children[0],r,theme,style,l,c,v)}
    fn operate(&self,t:&mut Tree,l:Layout<'_>,r:&Renderer,o:&mut dyn widget::Operation){self.child.as_widget().operate(&mut t.children[0],l,r,o);}
    fn on_event(&mut self,t:&mut Tree,e:Event,l:Layout<'_>,c:mouse::Cursor,r:&Renderer,cb:&mut dyn Clipboard,sh:&mut Shell<'_,Message>,v:&Rectangle)->event::Status{
        let status=self.child.as_widget_mut().on_event(&mut t.children[0],e.clone(),l,c,r,cb,sh,v);
        if matches!(e,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))) && status==event::Status::Captured {
            sh.request_redraw(iced::window::RedrawRequest::NextFrame);
        }
        status
    }
    fn mouse_interaction(&self,t:&Tree,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{self.child.as_widget().mouse_interaction(&t.children[0],l,c,v,r)}
    fn overlay<'b>(&'b mut self,t:&'b mut Tree,l:Layout<'_>,r:&Renderer,translation:Vector)->Option<overlay::Element<'b,Message,Theme,Renderer>>{
        let state=t.state.downcast_mut::<PickMotion>();
        if let Some(child)=self.child.as_widget_mut().overlay(&mut t.children[0],l,r,translation){
            Some(overlay::Element::new(Box::new(PickOverlay{child,start:&state.start,anchor:l.bounds()+translation})))
        }else{state.start.set(None);None}
    }
}
struct PickOverlay<'a>{child:overlay::Element<'a,Message,Theme,Renderer>,start:&'a std::cell::Cell<Option<Instant>>,anchor:Rectangle}
impl PickOverlay<'_>{fn fraction(&self)->f32{
    let t=(self.start.get().map_or(0.,|start|start.elapsed().as_secs_f32())/0.145).clamp(0.,1.);t*t*(3.-2.*t)
}}
impl Overlay<Message,Theme,Renderer> for PickOverlay<'_>{
    fn layout(&mut self,r:&Renderer,bounds:Size)->layout::Node{self.child.layout(r,bounds)}
    fn draw(&self,r:&mut Renderer,t:&Theme,s:&renderer::Style,l:Layout<'_>,c:mouse::Cursor){
        if self.start.get().is_none(){self.start.set(Some(Instant::now()));}
        self.child.draw(r,t,s,l,c);
        popup_motion::Paint{fraction:self.fraction(),interactive:true}.veil_from(r,l.bounds(),&l.bounds(),if l.bounds().y<self.anchor.y{popup_motion::RevealEdge::Bottom}else{popup_motion::RevealEdge::Top});
    }
    fn operate(&mut self,l:Layout<'_>,r:&Renderer,op:&mut dyn widget::Operation){self.child.operate(l,r,op);}
    fn on_event(&mut self,e:Event,l:Layout<'_>,c:mouse::Cursor,r:&Renderer,cb:&mut dyn Clipboard,sh:&mut Shell<'_,Message>)->event::Status{
        if self.fraction()<1.{sh.request_redraw(iced::window::RedrawRequest::NextFrame);}
        self.child.on_event(e,l,c,r,cb,sh)
    }
    fn mouse_interaction(&self,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{self.child.mouse_interaction(l,c,v,r)}
    fn is_over(&self,l:Layout<'_>,r:&Renderer,p:Point)->bool{self.child.is_over(l,r,p)}
}

#[cfg(test)]
#[test]
fn native_pick_motion_preserves_live_layout_and_option_selection() {
    let mut el=animate_pick(pick_list(vec!["12".to_string(),"16".to_string(),"20".to_string()],Some("12".to_string()),Message::SizePicked).width(Length::Fixed(90.)));
    let mut tree=Tree::new(el.as_widget());
    let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let size=Size::new(500.,360.);
    let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(Size::ZERO,size));
    let l=Layout::new(&node);let at=l.bounds().center();
    let mut messages=vec![];let mut sh=Shell::new(&mut messages);let mut cb=iced::advanced::clipboard::Null;
    let _=el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),l,mouse::Cursor::Available(at),&r,&mut cb,&mut sh,&Rectangle::with_size(size));
    let _=el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),l,mouse::Cursor::Available(at),&r,&mut cb,&mut sh,&Rectangle::with_size(size));
    {
        let mut overlay=el.as_widget_mut().overlay(&mut tree,l,&r,Vector::ZERO).expect("native picker open");
        let o=overlay.layout(&r,size);
        let b=Layout::new(&o).bounds();
        assert!(b.width>=90.&&b.height>30.);
        let at=Point::new(b.center_x(),b.y+b.height*0.5);
        for event in [mouse::Event::CursorMoved{position:at},mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
            let _=overlay.on_event(Event::Mouse(event),Layout::new(&o),mouse::Cursor::Available(at),&r,&mut cb,&mut sh);
        }
    }
    drop(sh);
    assert!(messages.into_iter().any(|m|matches!(m,Message::SizePicked(_))));
    assert!(tree.state.downcast_ref::<PickMotion>().start.get().is_none(),"layout/input alone must not consume the first rendered animation frame");
}

#[cfg(test)]
#[test]
fn adjacent_ink_strip_owns_only_gestures_that_start_inside() {
    let host=Size::new(700.,480.);
    let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let trigger:Element<'_,Message>=button("Trigger").width(48.).height(TOOL_BTN).into();
    let action:Element<'_,Message>=button("Action").width(164.).height(TOOL_BTN).on_press(Message::Noop).into();
    let mut el=adjacent_action(trigger,action);let mut tree=Tree::new(el.as_widget());
    let base=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(Size::ZERO,host));
    let mut o=el.as_widget_mut().overlay(&mut tree,Layout::new(&base),&r,Vector::ZERO).unwrap();let n=o.layout(&r,host);
    let b=Layout::new(&n).bounds();let inside=b.center();let outside=Point::new(500.,350.);
    let mut cb=iced::advanced::clipboard::Null;let mut msgs=vec![];let mut sh=Shell::new(&mut msgs);
    for (event,point) in [(mouse::Event::ButtonPressed(mouse::Button::Left),outside),(mouse::Event::CursorMoved{position:inside},inside),(mouse::Event::ButtonReleased(mouse::Button::Left),inside)]{
        assert_eq!(o.on_event(Event::Mouse(event),Layout::new(&n),mouse::Cursor::Available(point),&r,&mut cb,&mut sh),event::Status::Ignored);
        assert!(!o.is_over(Layout::new(&n),&r,inside),"passive overlay may not mask base cursor");
    }
    drop(sh);assert!(msgs.is_empty());
    let mut sh=Shell::new(&mut msgs);
    for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
        assert_eq!(o.on_event(Event::Mouse(event),Layout::new(&n),mouse::Cursor::Available(inside),&r,&mut cb,&mut sh),event::Status::Captured);
    }
    drop(sh);assert!(msgs.iter().any(|m|matches!(m,Message::Noop)));
}

#[cfg(test)]
#[test]
fn actual_native_pick_opening_frame_reveals_from_trigger_without_input_delay(){
    let mut el=animate_pick(pick_list(vec!["12".to_string(),"16".to_string(),"20".to_string(),"24".to_string()],Some("12".to_string()),Message::SizePicked).width(Length::Fixed(90.)));
    let mut tree=Tree::new(el.as_widget());
    let software=||Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let size=Size::new(500.,360.);
    let r=software();
    let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(Size::ZERO,size));
    let l=Layout::new(&node);let at=l.bounds().center();
    let mut messages=vec![];let mut sh=Shell::new(&mut messages);let mut cb=iced::advanced::clipboard::Null;
    let _=el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),l,mouse::Cursor::Available(at),&r,&mut cb,&mut sh,&Rectangle::with_size(size));
    let _=el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),l,mouse::Cursor::Available(at),&r,&mut cb,&mut sh,&Rectangle::with_size(size));
    drop(sh);
    let mut capture=|elapsed:Option<u64>|{
        tree.state.downcast_ref::<PickMotion>().start.set(elapsed.map(|ms|Instant::now()-Duration::from_millis(ms)));
        let mut r=software();
        let theme=Theme::Light;let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
        let mut overlay=el.as_widget_mut().overlay(&mut tree,l,&r,Vector::ZERO).expect("pick open");
        let o=overlay.layout(&r,size);let layout=Layout::new(&o);let rect=layout.bounds();
        r.with_layer(rect,|r|overlay.draw(r,&theme,&style,layout,mouse::Cursor::Unavailable));
        drop(overlay);
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut pix=tiny_skia::Pixmap::new(500,360).unwrap();let mut mask=tiny_skia::Mask::new(500,360).unwrap();let v=Rectangle::with_size(size);
        skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&iced::advanced::graphics::Viewport::with_physical_size(Size::new(500,360),1.),&[v],palette.background.base.color,&[]);
        (rect,pix)
    };
    let (a,opening)=capture(None);let (b,middle)=capture(Some(70));let(c,full)=capture(Some(220));assert_eq!(a,b);assert_eq!(b,c);
    let changed=|first:&tiny_skia::Pixmap,last:&tiny_skia::Pixmap,top:f32,bottom:f32|{
        let mut n=0;for y in (a.y+a.height*top).ceil() as u32..(a.y+a.height*bottom).floor() as u32{
            for x in (a.x+2.).ceil() as u32..(a.x+a.width-2.).floor() as u32{if first.pixel(x,y)!=last.pixel(x,y){n+=1;}}
        }n
    };
    let initial=changed(&opening,&full,0.05,0.35);
    assert!(initial>20&&changed(&opening,&full,0.65,0.95)>20,"actual opening must be visible");
    assert!(changed(&middle,&full,0.05,0.35)<initial/4,"revealed top remains normal");
    assert!(changed(&middle,&full,0.65,0.95)>20,"bottom is still revealing");
}

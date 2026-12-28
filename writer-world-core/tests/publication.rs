use writer_world_core::{document::Document,layout::{DocumentLayout,FixedMeasurer,LayoutConfig},models::{Page,PageKind,PagePatch},publication::*,ProjectDatabase};

fn row(id:i64,parent:Option<i64>,kind:&str,title:&str,sort_order:i64,content:&str)->Page {
    Page{id,parent_id:parent,node_type:kind.into(),title:title.into(),sort_order,content:content.into(),..Default::default()}
}
fn fixture()->Vec<Page>{
    vec![
        row(1,None,"folder","Folder",0,""),
        row(2,Some(1),"page","Zed",2,"<p>Last chapter</p>"),
        row(3,Some(1),"folder","Nested",1,""),
        row(4,Some(3),"page","B",0,"<p>Бета 🌍</p>"),
        row(5,Some(3),"page","a",0,"<p>Alpha 日本語</p>"),
        row(6,Some(3),"page","a",0,"<p>Duplicate title</p>"),
        row(7,Some(1),"page","Board",0,"ww:space:5"),
        row(8,None,"page","Map",1,"ww:map:"),
        row(9,None,"page","Other",2,"<p>Another chapter</p>"),
    ]
}
fn ids(s:&PublicationSnapshot)->Vec<i64>{s.chapters().iter().map(|c|c.id).collect()}

#[test]
fn ordered_dfs_scopes_validate_cycles_and_skip_pseudo_pages(){
    let all=PublicationSnapshot::from_pages(fixture(),PublicationScope::All).unwrap();
    assert_eq!(ids(&all),vec![5,6,4,2,9]);
    assert_eq!(all.chapters()[0].folder_titles,vec!["Folder","Nested"]);
    let mut reversed=fixture();reversed.reverse();
    assert_eq!(ids(&PublicationSnapshot::from_pages(reversed,PublicationScope::All).unwrap()),ids(&all));
    assert_eq!(ids(&PublicationSnapshot::from_pages(fixture(),PublicationScope::Folder(3)).unwrap()),vec![5,6,4]);
    assert_eq!(ids(&PublicationSnapshot::from_pages(fixture(),PublicationScope::Chapter(9)).unwrap()),vec![9]);
    assert!(PublicationSnapshot::from_pages(fixture(),PublicationScope::Chapter(7)).is_err());
    let mut broken=fixture();broken[0].parent_id=Some(3);
    assert!(PublicationSnapshot::from_pages(broken,PublicationScope::All).is_err());
}
#[test]
fn project_snapshot_reads_only_saved_data_and_layout_does_not_change_editor(){
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("print.nw")).unwrap();
    let folder=db.create_page("Folder",PageKind::Folder,None).unwrap();
    let id=db.create_page("Chapter",PageKind::Page,Some(folder)).unwrap();
    let html="<p>Сохранённый текст 世界</p>";
    db.update_page(id,&PagePatch{content:Some(html.into()),..Default::default()}).unwrap();
    let old=db.list_pages().unwrap();let before=db.connection().total_changes();
    let doc=Document::from_html(html);let m=FixedMeasurer::default();
    let editor=DocumentLayout::compute(&doc,LayoutConfig::default(),&m);
    let snap=PublicationSnapshot::read(&db,PublicationScope::Folder(folder)).unwrap();
    let layout=PrintLayout::compute(&snap,PrintConfig::book_a5(),&m).unwrap();
    assert_eq!(layout.contents[0].chapter_id,id);
    assert_eq!(db.connection().total_changes(),before);
    assert_eq!(db.list_pages().unwrap(),old);
    assert_eq!(editor,DocumentLayout::compute(&doc,LayoutConfig::default(),&m));
    let changed=PublicationSnapshot::from_pages(vec![row(id,None,"page","Different",0,"<p>New</p>")],PublicationScope::All).unwrap();
    assert!(layout.draw_page(&changed,0,&m).is_err());
}
#[test]
fn exact_physical_formats_mirror_gutter_and_validation(){
    assert_eq!(PaperFormat::ALL.len(),7);
    assert_eq!(PaperFormat::A4.size_mm(),(210.,297.));
    assert_eq!(PaperFormat::Letter.size_mm(),(215.9,279.4));
    let c=PrintConfig::book_a5();let a=c.geometry(0).unwrap();let b=c.geometry(1).unwrap();
    assert!((a.content_x_px*25.4/96.-22.).abs()<0.001);
    assert!((b.content_x_px*25.4/96.-15.).abs()<0.001);
    assert!((a.content_width_px-b.content_width_px).abs()<0.001);
    assert_eq!((a.width_mm,a.height_mm),(148.,210.));
    let mut invalid=c;invalid.margins.left=f32::NAN;assert!(invalid.validate().is_err());
    invalid=c;invalid.gutter_mm=200.;assert!(invalid.validate().is_err());
    invalid=c;invalid.margins.bottom=2.;assert!(invalid.validate().is_err());
    invalid.page_numbers=false;assert!(invalid.validate().is_ok());
}
#[test]
fn rich_draw_document_and_page_breaks(){
    let html=r#"<p>Привет <b>мир</b> <a href="writerworld-page://2">ссылка</a><img src="portrait.png" width="70" height="60"></p><table border="1"><tr><th><p>Заголовок</p></th><td><p>Ячейка 🌍</p></td></tr></table><div data-ww-manual-page-break="1"></div><p>Second sheet</p>"#;
    let snapshot=PublicationSnapshot::from_pages(vec![row(1,None,"page","Тест",0,html),row(2,None,"page","Other",1,"<p>Third chapter</p>")],PublicationScope::All).unwrap();
    let m=FixedMeasurer::default();let layout=PrintLayout::compute(&snapshot,PrintConfig::book_a5(),&m).unwrap();
    assert_eq!(layout.sheets.len(),3);
    assert_eq!(layout.spreads(),vec![[None,Some(0)],[Some(1),Some(2)]]);
    assert_eq!(layout.contents[1].first_page_number,3);
    let first=layout.draw_page(&snapshot,0,&m).unwrap();
    assert!((first.width_pt-148.*72./25.4).abs()<0.001);
    assert!(first.commands.iter().any(|c|matches!(c,DrawCommand::Image{src,..} if src=="portrait.png")));
    assert!(first.commands.iter().any(|c|matches!(c,DrawCommand::Rect{..})));
    assert!(first.commands.iter().any(|c|matches!(c,DrawCommand::Text{style,..} if style.link.as_deref()==Some("writerworld-page://2"))));
    assert!(first.commands.iter().any(|c|matches!(c,DrawCommand::Text{text,..} if text.contains("Ячейка"))));
    assert!(first.commands.iter().any(|c|matches!(c,DrawCommand::Text{text,..} if text=="1")));
    assert!(layout.draw_page(&snapshot,1,&m).unwrap().commands.iter().any(|c|matches!(c,DrawCommand::Text{text,..} if text.contains("Second sheet"))));
    assert!(layout.draw_page(&snapshot,2,&m).unwrap().commands.iter().any(|c|matches!(c,DrawCommand::Text{text,..} if text.contains("Third chapter"))));
}
#[test]
fn hundred_plus_sheets_no_skipped_paragraphs_and_deterministic_layout(){
    let html=(0..1800).map(|i|format!("<p>Marker {i:04} — текст 世界.</p>")).collect::<String>();
    let s=PublicationSnapshot::from_pages(vec![row(1,None,"page","Book",0,&html)],PublicationScope::All).unwrap();
    let c=PrintConfig::book_a5();let m=FixedMeasurer{default_size_pt:20.,..Default::default()};
    // Larger top/bottom margins create a compact book's short print column.
    let c=PrintConfig{margins:MarginsMm{top:65.,bottom:65.,..c.margins},..c};
    let a=PrintLayout::compute(&s,c,&m).unwrap();let b=PrintLayout::compute(&s,c,&m).unwrap();
    assert_eq!(a,b);assert!(a.sheets.len()>100,"{} sheets",a.sheets.len());
    let mut found=Vec::new();
    for i in 0..a.sheets.len(){for command in a.draw_page(&s,i,&m).unwrap().commands{
        if let DrawCommand::Text{text,..}=command{if text.starts_with("Marker "){found.push(text[..11].to_owned());}}
    }}
    let expected=(0..1800).map(|i|format!("Marker {i:04}")).collect::<Vec<_>>();
    assert_eq!(found,expected);
}
#[test]
fn oversized_images_fail_instead_of_truncating_content(){
    let s=PublicationSnapshot::from_pages(vec![row(1,None,"page","Image",0,"<p><img src='big.png' width='40' height='9000'></p>")],PublicationScope::All).unwrap();
    assert!(PrintLayout::compute(&s,PrintConfig::book_a5(),&FixedMeasurer::default()).is_err());
}

#[test]
fn print_numbered_lists_reserve_measured_marker_columns_and_keep_hanging_indent() {
    // All items in a contiguous group share the width required by its
    // widest marker, even across 1 -> 100 -> 1000 and physical page breaks.
    for &(n,size) in &[(1,32.),(110,12.),(1000,12.)] {
        let mut html=format!("<html><body style='font-family:Arial;font-size:{size}pt;'><ol>");
        for i in 1..=n{
            html.push_str(&format!("<li>Entry {i} — some long text to ensure the visual lines wrap within this numbered list, with a second segment and third segment that cannot all fit on one side of the book.</li>"));
        }
        html.push_str("</ol></body></html>");
        let snapshot=PublicationSnapshot::from_pages(vec![row(1,None,"page","List",0,&html)],PublicationScope::All).unwrap();
        let m=FixedMeasurer::default();
        let layout=PrintLayout::compute(&snapshot,PrintConfig::book_a5(),&m).unwrap();
        let mut seen=0;
        for i in 0..layout.sheets.len(){
            let commands=layout.draw_page(&snapshot,i,&m).unwrap().commands;
            let sheet=&layout.sheets[i];
            let mut indent:Option<f32>=None;
            for windows in commands.windows(2){
                if let [DrawCommand::Text{text,x_pt,width_pt,..},DrawCommand::Text{text:entry,x_pt:ex,..}]=windows{
                    if text.ends_with('.') && text[..text.len()-1].parse::<usize>().is_ok(){
                        seen+=1;assert_eq!(text, &format!("{seen}."));
                        assert!(entry.starts_with("Entry "), "{entry:?}");
                        assert!(*x_pt+*width_pt+4.4<=*ex,"marker overlaps at {text}: {x_pt}+{width_pt}>{ex}");
                        let local=*ex-sheet.geometry.content_x_px*0.75;
                        if let Some(old)=indent {assert!((old-local).abs()<0.01);}
                        indent=Some(local);
                    }
                }
            }
            // Every continuation line uses exactly the same x as its first
            // line in document coordinates (mirrored page origin is separate).
            for item in &sheet.page.items{
                if let writer_world_core::layout::PlacedItem::Lines{lines,..}=item{
                    assert!(lines.iter().all(|l|(l.x-lines[0].x).abs()<0.01));
                }
            }
        }
        assert_eq!(seen,n);
        // Original editor layout retains its old 24px indent and caches.
        let doc=Document::from_html(&html);
        let ordinary=DocumentLayout::compute(&doc,LayoutConfig::default(),&m);
        let writer_world_core::layout::PlacedItem::Lines{lines,..}=&ordinary.pages[0].items[0]else{panic!("list paragraph")};
        let p=match &doc.blocks[0]{writer_world_core::document::Block::Paragraph(p)=>p,_=>panic!("paragraph")};
        let expected=96.0+p.style.margin_left.unwrap_or(0.0)+p.list.unwrap().level.max(1) as f32*24.0;
        assert!((lines[0].x-expected).abs()<0.01);
    }
}
#[test]
fn print_rejects_bad_explicit_image_dimensions_before_tolerant_parser() {
    for invalid in ["nan","NaN","inf","-inf","-9","0","0px","0.5px","junk","1e999",""] {
        for dimension in ["width","height"] {
            let html=format!("<p><img src='safe.png' {dimension}='{invalid}'></p>");
            let result=PublicationSnapshot::from_pages(vec![row(1,None,"page","Image",0,&html)],PublicationScope::All);
            assert!(result.is_err(),"accepted {dimension}={invalid:?}");
        }
    }
    for attrs in ["","width='70pt' height='60px'","width='40'","height='80.5'"] {
        let html=format!("<p><img src='safe.png' {attrs}></p>");
        let s=PublicationSnapshot::from_pages(vec![row(1,None,"page","Image",0,&html)],PublicationScope::All).unwrap();
        assert!(PrintLayout::compute(&s,PrintConfig::book_a5(),&FixedMeasurer::default()).is_ok());
    }
}

#[test]
fn print_uses_common_baseline_for_mixed_sizes_and_font_metrics() {
    use writer_world_core::{document::CharStyle,layout::TextMeasurer};
    struct DistinctFonts;
    impl TextMeasurer for DistinctFonts{
        fn text_width(&self,t:&str,s:&CharStyle)->f32{
            t.chars().count() as f32*s.font_size_pt.unwrap_or(12.)*0.8
        }
        fn line_height(&self,s:&CharStyle)->f32 {
            s.font_size_pt.unwrap_or(12.)*if s.font_family.as_deref()==Some("Face Two"){1.2}else{2.4}
        }
        fn baseline_offset(&self,s:&CharStyle)->f32 {
            s.font_size_pt.unwrap_or(12.)*if s.font_family.as_deref()==Some("Face Two"){1.0}else{0.5}
        }
    }
    let html="<html><body style='font-family:Face One;font-size:12pt'><p>First <span style='font-family:Face Two;font-size:20pt'>Second</span> third.</p><p>Following.</p></body></html>";
    let snapshot=PublicationSnapshot::from_pages(vec![row(1,None,"page","Mixed",0,html)],PublicationScope::All).unwrap();
    let m=DistinctFonts;let layout=PrintLayout::compute(&snapshot,PrintConfig::book_a5(),&m).unwrap();
    let cmds=layout.draw_page(&snapshot,0,&m).unwrap().commands;
    let runs=cmds.iter().filter_map(|c| match c{
        DrawCommand::Text{text,y_pt,height_pt,style,..} if text.contains("First")||text.contains("Second")||text.contains("third.")=>Some((*y_pt+m.baseline_offset(style)*0.75,*y_pt+*height_pt)),
        _=>None,
    }).collect::<Vec<_>>();
    assert_eq!(runs.len(),3);
    assert!(runs.iter().all(|r|(r.0-runs[0].0).abs()<0.001),"{runs:?}");
    let following=cmds.iter().find_map(|c|match c{DrawCommand::Text{text,y_pt,..} if text=="Following."=>Some(*y_pt),_=>None}).unwrap();
    assert!(runs.iter().all(|r|following>=r.1-0.01));
}

#[test]
fn print_nested_list_labels_preserve_ordinary_numbering_and_restart_rules() {
    let html="<ol><li>Outer one<ul><li>Inner one</li><li>Inner two</li></ul></li><li>Outer two<ol type='A'><li>Nested one</li></ol></li><li>Outer three</li></ol><p>Break</p><ol type='I'><li>New one</li><li>New two</li></ol>";
    let doc=Document::from_html(html);
    let ordinary=DocumentLayout::compute(&doc,LayoutConfig::default(),&FixedMeasurer::default());
    fn labels(pages:impl Iterator<Item=writer_world_core::layout::PageLayout>)->Vec<String>{
        pages.flat_map(|p|p.items).flat_map(|item| match item{
            writer_world_core::layout::PlacedItem::Lines{lines,..}=>lines.into_iter().filter_map(|l|l.marker).collect::<Vec<_>>(),
            _=>Vec::new(),
        }).collect()
    }
    let old=labels(ordinary.pages.into_iter());
    assert!(old.len()>=6,"{old:?}");
    let snapshot=PublicationSnapshot::from_pages(vec![row(1,None,"page","Nested",0,html)],PublicationScope::All).unwrap();
    let m=FixedMeasurer::default();
    let layout=PrintLayout::compute(&snapshot,PrintConfig::book_a5(),&m).unwrap();
    assert_eq!(labels(layout.sheets.iter().map(|s|s.page.clone())),old);
    for i in 0..layout.sheets.len(){assert!(layout.draw_page(&snapshot,i,&m).is_ok());}
}

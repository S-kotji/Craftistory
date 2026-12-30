use writer_world_core::{models::{BoardCard,BoardConnection},story_graph::{calculate_mixed_board_layout_with_sizes,FlowLayoutOptions}};
fn c(id:i64,kind:&str,w:f64,h:f64)->BoardCard{BoardCard{id,board_id:1,card_type:kind.into(),width:w,height:h,x:900.,y:1000.,..Default::default()}}
fn edge(id:i64,a:i64,b:i64,sa:&str,ta:&str)->BoardConnection{BoardConnection{id,board_id:1,source_card_id:a,target_card_id:b,source_anchor:sa.into(),target_anchor:ta.into(),..Default::default()}}
fn calculate(cards:&[BoardCard],edges:&[BoardConnection])->std::collections::HashMap<i64,(f64,f64)>{
    calculate_mixed_board_layout_with_sizes(cards,edges,FlowLayoutOptions{start_x:80.,start_y:80.,column_gap:0.,row_gap:0.},|c|(c.width,c.height))
}
fn separated(cards:&[BoardCard],positions:&std::collections::HashMap<i64,(f64,f64)>){
    assert_eq!(positions.len(),cards.len());
    for(i,a)in cards.iter().enumerate(){for b in &cards[i+1..]{
        let(ax,ay)=positions[&a.id];let(bx,by)=positions[&b.id];
        assert!(ax+a.width<=bx||bx+b.width<=ax||ay+a.height<=by||by+b.height<=ay,"{} and {}",a.id,b.id);
    }}
}
#[test]
fn mixed_layout_respects_dominant_saved_port_axis_cycles_and_components(){
    let cards=vec![c(1,"character",310.,180.),c(2,"scene",352.,230.),c(3,"hub",220.,170.),c(4,"location",270.,176.),c(5,"item",170.,120.),c(6,"note",240.,140.)];
    let mut edges=vec![edge(1,1,2,"bottom","top"),edge(2,2,3,"bottom","top"),edge(3,3,4,"bottom","top"),edge(4,4,3,"right","left")];
    let p=calculate(&cards,&edges);
    separated(&cards,&p);
    assert!(p[&1].1<p[&2].1&&p[&2].1<p[&3].1&&p[&3].1<p[&4].1);
    // Connecting vertical ports no longer makes a huge cross-board loop.
    for(a,b)in [(1,2),(2,3),(3,4)]{
        let ca=cards.iter().find(|c|c.id==a).unwrap();let cb=cards.iter().find(|c|c.id==b).unwrap();
        assert_eq!(p[&a].0+ca.width/2.,p[&b].0+cb.width/2.);
        assert!((p[&b].1-(p[&a].1+ca.height))<=125.);
    }
    // Duplicate labels/ports don't introduce extra layout dependencies.
    edges.push(edge(5,1,2,"bottom","top"));
    assert_eq!(calculate(&cards,&edges),p);
    let mut shuffled=cards.clone();shuffled.reverse();edges.reverse();
    assert_eq!(calculate(&shuffled,&edges),p);
}
#[test]
fn reverse_horizontal_ports_keep_edges_short_and_independent_atlas_cards_are_arranged(){
    let cards=vec![c(1,"character",310.,180.),c(2,"location",270.,176.),c(3,"organization",260.,200.)];
    let p=calculate(&cards,&[edge(1,1,2,"left","right")]);
    separated(&cards,&p);
    assert!(p[&2].0+cards[1].width<p[&1].0);
    assert_eq!(p[&1].1+cards[0].height/2.,p[&2].1+cards[1].height/2.);
    assert_eq!(calculate(&cards,&[]).len(),3);
}

#[test]
fn cycle_entry_follows_reached_path_not_insertion_order(){
    let cards=vec![c(40,"character",310.,180.),c(30,"scene",352.,230.),c(20,"hub",220.,170.),c(10,"location",270.,176.)];
    let edges=vec![edge(1,40,30,"right","left"),edge(2,30,20,"right","left"),edge(3,20,10,"right","left"),edge(4,10,20,"bottom","top")];
    let p=calculate(&cards,&edges);separated(&cards,&p);
    assert!(p[&40].0<p[&30].0&&p[&30].0<p[&20].0&&p[&20].0<p[&10].0);
}

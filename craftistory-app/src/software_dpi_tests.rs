//! Real TinySkia raster regression tests, no simulated GPU or OS event timing.

use super::*;
use iced::advanced::{layout, renderer, widget::Tree};
use iced_tiny_skia::core::{self, Transformation};
use iced_tiny_skia::core::Renderer as _;
use iced_tiny_skia::core::svg::Renderer as _;

const SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="16" viewBox="0 0 32 16"><rect width="32" height="16" fill="#d11020"/><rect x="1" y="1" width="8" height="5" fill="#1ee470"/></svg>"##;
const LOGICAL: Size = Size::new(160., 136.);
const SVG_BOUNDS: Rectangle = Rectangle { x: 48., y: 48., width: 64., height: 32. };
const CLIP: Rectangle = Rectangle { x: 72., y: 40., width: 24., height: 56. };

fn svg_image(angle: f32, opacity: f32) -> core::Svg {
    core::Svg::new(svg::Handle::from_memory(SVG))
        .rotation(core::Radians(angle))
        .opacity(opacity)
}

fn software() -> iced_tiny_skia::Renderer {
    iced_tiny_skia::Renderer::new(iced::Font::DEFAULT, iced::Pixels(12.))
}

fn raster(r: &mut iced_tiny_skia::Renderer, logical: Size, scale: f32) -> tiny_skia::Pixmap {
    let (w,h) = ((logical.width*scale) as u32, (logical.height*scale) as u32);
    let mut pixmap = tiny_skia::Pixmap::new(w,h).unwrap();
    let mut mask = tiny_skia::Mask::new(w,h).unwrap();
    let viewport = iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),scale as f64);
    r.draw::<&str>(&mut pixmap.as_mut(),&mut mask,&viewport,&[Rectangle::with_size(logical)],Color::WHITE,&[]);
    pixmap
}

fn scale_rect(bounds: Rectangle, scale: f32) -> Rectangle {
    Rectangle { x: bounds.x*scale, y: bounds.y*scale, width: bounds.width*scale, height: bounds.height*scale }
}

fn scene(scale: f32, nested: bool, angle: f32, opacity: f32, clipped: bool) -> tiny_skia::Pixmap {
    let mut r = software();
    if nested {
        // (24,16) + 2 * ((4,4) + (8,12)) = (48,48), 32×16 * 2.
        // Widget and scroll transformations must be applied before DPI exactly once.
        r.start_transformation(Transformation::translate(24.,16.));
        r.start_transformation(Transformation::scale(2.));
        r.start_transformation(Transformation::translate(4.,4.));
        if clipped {
            r.start_layer(Rectangle { x: 20., y: 8., width: 12., height: 28. });
        }
        r.draw_svg(svg_image(angle,opacity),Rectangle { x: 8., y: 12., width: 32., height: 16. });
        if clipped { r.end_layer(); }
        r.end_transformation(); r.end_transformation(); r.end_transformation();
    } else {
        if clipped { r.start_layer(CLIP); }
        r.draw_svg(svg_image(angle,opacity),SVG_BOUNDS);
        if clipped { r.end_layer(); }
    }
    raster(&mut r,LOGICAL,scale)
}

// Independent physical-coordinate placement at unit DPI. This exercises
// the same upstream SVG rasterizer, but has no logical→physical transform.
fn physical_oracle(scale: f32, angle: f32, opacity: f32, clipped: bool) -> tiny_skia::Pixmap {
    let mut r = software();
    let logical = Size::new(LOGICAL.width*scale,LOGICAL.height*scale);
    if clipped { r.start_layer(scale_rect(CLIP,scale)); }
    r.draw_svg(svg_image(angle,opacity),scale_rect(SVG_BOUNDS,scale));
    if clipped { r.end_layer(); }
    raster(&mut r, logical, 1.)
}

fn ink_bounds(pixmap: &tiny_skia::Pixmap, background: [u8;4]) -> Option<(u32,u32,u32,u32)> {
    let (w,h) = (pixmap.width(),pixmap.height());
    let mut x0=w;let mut y0=h;let mut x1=0;let mut y1=0;
    for (i,pixel) in pixmap.data().chunks_exact(4).enumerate() {
        if pixel!=background {
            let x=(i as u32)%w;let y=(i as u32)/w;
            x0=x0.min(x);y0=y0.min(y);x1=x1.max(x+1);y1=y1.max(y+1);
        }
    }
    (x1>x0&&y1>y0).then_some((x0,y0,x1,y1))
}

#[test]
fn svg_physical_pixels_match_unit_dpi_reference_for_translation_scale_rotation_and_clip() {
    for dpi in [1.,1.25,1.5,2.] {
        for nested in [false,true] {
            for (angle,opacity,clipped) in [(0.,1.,false),(0.,0.4,true),(0.37,0.8,false),(0.37,1.,true)] {
                let actual=scene(dpi,nested,angle,opacity,clipped);
                let reference=physical_oracle(dpi,angle,opacity,clipped);
                assert!(ink_bounds(&reference,[255;4]).is_some());
                assert!(actual.data()==reference.data(),"wrong raster placement dpi={dpi} nested={nested} angle={angle} opacity={opacity} clip={clipped}");
                if angle==0. && !clipped {
                    assert_eq!(ink_bounds(&actual,[255;4]),
                        Some(((48.*dpi) as u32,(48.*dpi) as u32,(112.*dpi) as u32,(80.*dpi) as u32)));
                }
            }
        }
    }
}

fn draw_button<'a>(element: &Element<'a,Message>, tree: &Tree, node: &layout::Node, theme: &Theme, dpi: f32) -> (tiny_skia::Pixmap,Vec<Rectangle>) {
    let screen = Rectangle::with_size(Size::new(80.,64.));
    let mut renderer=Renderer::Secondary(software());
    element.as_widget().draw(tree,&mut renderer,theme,&renderer::Style{text_color:theme.extended_palette().background.base.text},
        iced::advanced::Layout::new(node),mouse::Cursor::Unavailable,&screen);
    let Renderer::Secondary(mut renderer)=renderer else {panic!()};
    let images=renderer.layers().iter().flat_map(|layer|layer.images.iter())
        .filter_map(|image|match image { iced_tiny_skia::graphics::Image::Vector(_,bounds)=>Some(*bounds), _=>None }).collect();
    (raster(&mut renderer,screen.size(),dpi),images)
}

#[test]
fn actual_toolbar_button_ink_stays_inside_centered_physical_icon_and_click_uses_logical_bounds() {
    let size=Size::new(80.,64.);
    let screen=Rectangle::with_size(size);
    let software=Renderer::Secondary(software());
    for (theme,dark) in [(Theme::Light,false),(Theme::Dark,true)] {
        for dpi in [1.,1.25,1.5,2.] {
            // The same real toolbar icon handle and compact-grid construction
            // as production, explicitly using each theme's SVG color.
            let icon=svg(toolbar_icon_handle(ICON_ZOOM_OUT,false,dark))
                .width(Length::Fixed(ICON_PX)).height(Length::Fixed(ICON_PX))
                .content_fit(iced::ContentFit::Contain);
            let mut element:Element<'_,Message>=button(container(icon).center(Length::Fill))
                .width(Length::Fixed(TOOL_BTN)).height(Length::Fixed(TOOL_BTN)).padding(4)
                .style(ui_btn_style(false)).on_press(Message::PageZoom(-10)).into();
            let blank:Element<'_,Message>=button(container(iced::widget::Space::new(Length::Fixed(ICON_PX),Length::Fixed(ICON_PX))).center(Length::Fill))
                .width(Length::Fixed(TOOL_BTN)).height(Length::Fixed(TOOL_BTN)).padding(4)
                .style(ui_btn_style(false)).on_press(Message::PageZoom(-10)).into();
            let mut tree=Tree::new(element.as_widget());
            let mut blank_tree=Tree::new(blank.as_widget());
            let limits=layout::Limits::new(Size::ZERO,size);
            let node=element.as_widget().layout(&mut tree,&software,&limits).move_to(Point::new(16.,12.));
            let blank_node=blank.as_widget().layout(&mut blank_tree,&software,&limits).move_to(Point::new(16.,12.));
            let control=node.bounds();
            assert_eq!(control,Rectangle{x:16.,y:12.,width:28.,height:28.});
            let (actual,images)=draw_button(&element,&tree,&node,&theme,dpi);
            let (empty,no_images)=draw_button(&blank,&blank_tree,&blank_node,&theme,dpi);
            assert!(no_images.is_empty());assert_eq!(images.len(),1);
            let icon=images[0];
            assert_eq!(icon,Rectangle{x:21.,y:17.,width:18.,height:18.});
            let mut min=(actual.width(),actual.height());let mut max=(0,0);
            for (i,(a,b)) in actual.data().chunks_exact(4).zip(empty.data().chunks_exact(4)).enumerate() {
                if a!=b {
                    let x=(i as u32)%actual.width();let y=(i as u32)/actual.width();
                    min.0=min.0.min(x);min.1=min.1.min(y);max.0=max.0.max(x+1);max.1=max.1.max(y+1);
                }
            }
            assert!(max.0>min.0&&max.1>min.1,"icon disappeared at dpi {dpi} dark={dark}");
            assert!(min.0>=(icon.x*dpi).floor() as u32&&min.1>=(icon.y*dpi).floor() as u32
                &&max.0<=((icon.x+icon.width)*dpi).ceil() as u32&&max.1<=((icon.y+icon.height)*dpi).ceil() as u32,
                "icon ink escaped its allocated physical bounds at dpi={dpi} dark={dark}: {min:?}..{max:?} icon={icon:?}");
            let center=control.center();let physical=Point::new(center.x*dpi,center.y*dpi);
            let cursor=mouse::Cursor::Available(Point::new(physical.x/dpi,physical.y/dpi));
            let mut messages=Vec::new();let mut shell=iced::advanced::Shell::new(&mut messages);
            let mut clipboard=iced::advanced::clipboard::Null;
            for ev in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)] {
                let _=element.as_widget_mut().on_event(&mut tree,Event::Mouse(ev),iced::advanced::Layout::new(&node),cursor,&software,&mut clipboard,&mut shell,&screen);
            }
            drop(shell);
            assert!(matches!(messages.as_slice(),[Message::PageZoom(-10)]));
        }
    }
}

const CLIP_ROTATED_ONLY: Rectangle = Rectangle { x: 68., y: 32., width: 24., height: 12. };

#[test]
fn rotation_crosses_the_unrotated_bounds_and_respects_physical_clip() {
    for scale in [1.,1.25,1.5,2.] {
        let mut r=software();
        r.start_layer(CLIP_ROTATED_ONLY);
        r.draw_svg(svg_image(std::f32::consts::FRAC_PI_2,1.),SVG_BOUNDS);
        r.end_layer();
        let actual=raster(&mut r,LOGICAL,scale);
        let full=scene(scale,false,std::f32::consts::FRAC_PI_2,1.,false);
        let (w,h)=(actual.width(),actual.height());
        let clip=scale_rect(CLIP_ROTATED_ONLY,scale);
        let mut expected=full.clone();
        for y in 0..h {for x in 0..w {
            if x<(clip.x as u32)||x>=((clip.x+clip.width) as u32)||y<(clip.y as u32)||y>=((clip.y+clip.height) as u32) {
                let i=((y*w+x)*4) as usize;expected.data_mut()[i..i+4].copy_from_slice(&[255;4]);
            }
        }}
        assert!(ink_bounds(&expected,[255;4]).is_some(),"rotated reference does not intersect clip at {scale}");
        assert!(actual.data()==expected.data(),"rotation clip incorrectly skips or leaks pixels at dpi {scale}");
    }
}

#[test]
fn raster_fractional_origin_rotation_opacity_and_clip_match_analytic_physical_reference(){
    use iced_tiny_skia::core::image::Renderer as _;
    // Low-resolution raster exaggerated deliberately, ordinary positive
    // fractional destination and nonuniform scaling. Symmetric red/blue
    // source colors leave the renderer's existing BGR convention untouched.
    let (sw,sh)=(5u32,3u32);
    let bytes=(0..sw*sh).flat_map(|i|if i==7{[16,222,16,96]}else if i%2==0{[232,16,232,255]}else{[24,180,24,255]}).collect::<Vec<_>>();
    let handle=core::image::Handle::from_rgba(sw,sh,bytes.clone());
    let mut source=tiny_skia::Pixmap::new(sw,sh).unwrap();
    for (out,rgba) in source.data_mut().chunks_exact_mut(4).zip(bytes.chunks_exact(4)){
        let color=tiny_skia::ColorU8::from_rgba(rgba[0],rgba[1],rgba[2],rgba[3]).premultiply();
        out.copy_from_slice(&[color.red(),color.green(),color.blue(),color.alpha()]);
    }
    let rect=Rectangle{x:41.25,y:36.5,width:57.5,height:31.25};
    let mut violations=vec![];
    for dpi in [1.,1.25,1.5,2.]{for (angle,opacity,clipped) in [(0f32,1f32,false),(0.,0.4,true),(0.37,0.8,false),(0.37,1.,true)]{
        let mut r=software();
        if clipped{r.start_layer(CLIP);}
        r.draw_image(core::Image::new(handle.clone()).rotation(core::Radians(angle)).opacity(opacity)
            .filter_method(core::image::FilterMethod::Nearest),rect);
        if clipped{r.end_layer();}
        let actual=raster(&mut r,LOGICAL,dpi);
        let mut expected=tiny_skia::Pixmap::new(actual.width(),actual.height()).unwrap();
        expected.fill(tiny_skia::Color::WHITE);
        // Independent analytic affine coefficients: source pixel (u,v) maps
        // to the destination rect and DPI, then rotates around its center.
        // No source-space integer origin or Iced layout transform is used.
        let physical=scale_rect(rect,dpi);
        let center=physical.center();let c=angle.cos();let s=angle.sin();
        let sx=physical.width/sw as f32;let sy=physical.height/sh as f32;
        let dx=physical.x-center.x;let dy=physical.y-center.y;
        let affine=tiny_skia::Transform::from_row(c*sx,s*sx,-s*sy,c*sy,center.x+c*dx-s*dy,center.y+s*dx+c*dy);
        expected.draw_pixmap(0,0,source.as_ref(),&tiny_skia::PixmapPaint{
            quality:tiny_skia::FilterQuality::Nearest,opacity,..Default::default()
        },affine,None);
        if clipped{
            let clip=scale_rect(CLIP,dpi);let (w,h)=(expected.width(),expected.height());
            for y in 0..h{for x in 0..w{
                if x<(clip.x as u32)||x>=((clip.x+clip.width) as u32)||y<(clip.y as u32)||y>=((clip.y+clip.height) as u32){
                    let i=((y*w+x)*4) as usize;expected.data_mut()[i..i+4].copy_from_slice(&[255;4]);
                }
            }}
        }
        let expected_bbox=ink_bounds(&expected,[255;4]).expect("oracle must paint");
        let actual_bbox=ink_bounds(&actual,[255;4]);
        let changed=actual.data().chunks_exact(4).zip(expected.data().chunks_exact(4)).filter(|(a,b)|a!=b).count();
        eprintln!("raster DPI {dpi} angle {angle} clipped={clipped}: expected={expected_bbox:?} actual={actual_bbox:?} changed={changed}");
        // Independent f32 matrix multiplication can round the exact boundary
        // one way or another. Permit at most two edge pixels in the rotated
        // cases; unrotated exact oracle is bit-identical.
        if actual_bbox!=Some(expected_bbox)||changed>if angle==0.{0}else{2}{
            violations.push(format!("DPI {dpi} angle {angle} clipped={clipped}: expected={expected_bbox:?}, actual={actual_bbox:?}, diff={changed}"));
        }
    }}
    assert!(violations.is_empty(),"fractional physical raster origin mismatch: {violations:#?}");
}

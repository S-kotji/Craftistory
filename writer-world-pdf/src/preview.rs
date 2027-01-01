//! One-sheet preview from actual print geometry and installed font outlines.
//! Never rasterizes the final PDF: only the on-screen preview is a bitmap.
use super::{FontSet,PreparedPublication,PdfResult,color,pdf_label,ltr_script_runs};
use writer_world_core::publication::{DrawPage,DrawCommand};
use tiny_skia::{Color,FillRule,IntSize,Paint,PathBuilder,Pixmap,PixmapPaint,Rect,Transform};
use ttf_parser::{GlyphId,OutlineBuilder};

#[derive(Clone)]
pub struct PreviewFrame {
    pub width_px:u32,pub height_px:u32,pub rgba:Vec<u8>,
    pub width_pt:f32,pub height_pt:f32,
    pub sheet_index:usize,pub total:usize,pub page_number:Option<u32>,
}
impl std::fmt::Debug for PreviewFrame{
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        f.debug_struct("PreviewFrame").field("width_px",&self.width_px).field("height_px",&self.height_px).field("sheet_index",&self.sheet_index).field("total",&self.total).finish()
    }
}
fn paint(value:&str)->PdfResult<Paint<'static>>{
    color(value)?; // same accepted color dialect as PDF
    let n=u32::from_str_radix(value.trim_start_matches('#'),16)?;
    let mut p=Paint::default();p.set_color_rgba8((n>>16)as u8,(n>>8)as u8,n as u8,255);
    Ok(p)
}
fn rect(pixmap:&mut Pixmap,x:f32,y:f32,w:f32,h:f32,scale:f32,p:&Paint<'_>)->PdfResult<()>{
    if w==0.||h==0.{return Ok(());}
    let r=Rect::from_xywh(x*scale,y*scale,w*scale,h*scale).ok_or_else(||pdf_label("PdfInvalidPreviewGeometry","Некорректная геометрия предпросмотра"))?;
    // TinySkia 0.11.4's AA rect fast path asserts for a fractional
    // vertical border crossing two pixels but containing no complete pixel.
    // Use its general vector fill for precisely that geometry; otherwise
    // retain the established preview raster path (including horizontal rules).
    let l=(r.left()*256.).round() as i32;let right=(r.right()*256.).round() as i32;
    if l<right && (l>>8)!=((right-1)>>8) && ((l+255)>>8)>=(right>>8){
        let path=PathBuilder::from_rect(r);pixmap.fill_path(&path,p,FillRule::Winding,Transform::identity(),None);
    }else{pixmap.fill_rect(r,p,Transform::identity(),None);}
    Ok(())
}
struct GlyphOutline{ path:PathBuilder,ox:f32,oy:f32,unit:f32,scale:f32 }
impl GlyphOutline{
    fn point(&self,x:f32,y:f32)->(f32,f32){((self.ox+x*self.unit)*self.scale,(self.oy-y*self.unit)*self.scale)}
}
impl OutlineBuilder for GlyphOutline{
    fn move_to(&mut self,x:f32,y:f32){let (x,y)=self.point(x,y);self.path.move_to(x,y);}
    fn line_to(&mut self,x:f32,y:f32){let (x,y)=self.point(x,y);self.path.line_to(x,y);}
    fn quad_to(&mut self,x1:f32,y1:f32,x:f32,y:f32){let (x1,y1)=self.point(x1,y1);let (x,y)=self.point(x,y);self.path.quad_to(x1,y1,x,y);}
    fn curve_to(&mut self,x1:f32,y1:f32,x2:f32,y2:f32,x:f32,y:f32){let (x1,y1)=self.point(x1,y1);let (x2,y2)=self.point(x2,y2);let (x,y)=self.point(x,y);self.path.cubic_to(x1,y1,x2,y2,x,y);}
    fn close(&mut self){self.path.close();}
}

pub(super) fn render(prepared:&PreparedPublication,index:usize,page:&DrawPage,fonts:&FontSet,max_width:u32,max_height:u32)->PdfResult<PreviewFrame>{
    let max_width=max_width.clamp(64,1200);let max_height=max_height.clamp(64,1200);
    if page.width_pt<=0.||page.height_pt<=0.||!page.width_pt.is_finite()||!page.height_pt.is_finite(){return Err(pdf_label("PdfInvalidSheetFormat","Некорректный формат листа").into());}
    let scale=(max_width as f32/page.width_pt).min(max_height as f32/page.height_pt);
    let w=(page.width_pt*scale).round().max(1.) as u32;
    let h=(page.height_pt*scale).round().max(1.) as u32;
    let mut pixmap=Pixmap::new(w,h).ok_or_else(||pdf_label("PdfCreatePreviewFailed","Не удалось создать предпросмотр"))?;
    pixmap.fill(Color::WHITE);
    for cmd in &page.commands{
        match cmd {
            DrawCommand::Rect{x_pt,y_pt,width_pt,height_pt,color:c}=>{
                rect(&mut pixmap,*x_pt,*y_pt,*width_pt,*height_pt,scale,&paint(c)?)?;
            },
            DrawCommand::Image{src,x_pt,y_pt,width_pt,height_pt}=>{
                let approved=prepared.images.cache.get(src).ok_or_else(||pdf_label("PdfImageValidationFailed","Изображение не прошло проверку"))?;
                let rgba=approved.rgba()?;
                let iw=(*width_pt*scale).round().max(1.) as u32;let ih=(*height_pt*scale).round().max(1.) as u32;
                if iw>1200||ih>1200{return Err(pdf_label("PdfImageOutsidePreview","Изображение вне области предпросмотра").into());}
                let mut raw=image::imageops::resize(&rgba,iw,ih,image::imageops::FilterType::Triangle).into_raw();
                for px in raw.chunks_exact_mut(4){
                    let a=u16::from(px[3]);for x in &mut px[..3]{*x=((u16::from(*x)*a+127)/255) as u8;}
                }
                let image=Pixmap::from_vec(raw,IntSize::from_wh(iw,ih).ok_or_else(||pdf_label("PdfImageSize","Размер изображения"))?).ok_or_else(||pdf_label("PdfCreateImageFailed","Не удалось создать изображение"))?;
                pixmap.draw_pixmap((*x_pt*scale).round() as i32,(*y_pt*scale).round() as i32,image.as_ref(),&PixmapPaint::default(),Transform::identity(),None);
            },
            DrawCommand::Text{text,x_pt,y_pt,width_pt,height_pt,style:s}=>{
                if text.is_empty(){continue;}
                let (actual,asc,height)=fonts.shape(text,s)?;
                if (actual-*width_pt).abs()>0.05||(height-*height_pt).abs()>0.05{return Err(pdf_label("PdfLineMetricsMismatch","Метрики строки не совпали с раскладкой").into());}
                let face_data=fonts.face(s)?;let size=FontSet::size(s)?;
                let face=ttf_parser::Face::parse(&face_data.bytes,face_data.index).map_err(|_|pdf_label("PdfInvalidFont","Недействительный шрифт"))?;
                let units=face.units_per_em() as f32;let unit=size/units;
                let rb=rustybuzz::Face::from_face(face.clone());
                let mut x=*x_pt;let mut baseline=*y_pt+asc;
                let p=paint(s.color.as_deref().unwrap_or("#000000"))?;
                for &run in ltr_script_runs(text)?.as_slice(){
                let mut buf=rustybuzz::UnicodeBuffer::new();buf.push_str(run);buf.guess_segment_properties();
                let shaped=rustybuzz::shape(&rb,&[],buf);
                for (info,pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()){
                    let mut b=GlyphOutline{path:PathBuilder::new(),
                        ox:x+pos.x_offset as f32/units*size,oy:baseline-pos.y_offset as f32/units*size,
                        unit,scale};
                    let outlined=face.outline_glyph(GlyphId(u16::try_from(info.glyph_id).map_err(|_|pdf_label("PdfInvalidGlyph","Недопустимый глиф"))?),&mut b).is_some();
                    if let Some(path)=b.path.finish(){pixmap.fill_path(&path,&p,FillRule::Winding,Transform::identity(),None);}
                    else if !outlined && !run.get(info.cluster as usize..).and_then(|t|t.chars().next()).is_some_and(char::is_whitespace){
                        // No silent disappearing unsupported color/bitmap glyphs.
                        return Err(pdf_label("PdfFontNoGlyphOutline","Шрифт не содержит контура символа для предпросмотра").into());
                    }
                    x+=pos.x_advance as f32/units*size;
                    baseline-=pos.y_advance as f32/units*size;
                }
                }
                if s.underline&&actual>0. {
                    rect(&mut pixmap,*x_pt,*y_pt+asc+size*0.08,actual,(size*0.06).max(0.5),scale,&p)?;
                }
            },
        }
    }
    Ok(PreviewFrame{width_px:w,height_px:h,rgba:pixmap.take(),width_pt:page.width_pt,height_pt:page.height_pt,
        sheet_index:index,total:prepared.page_count(),page_number:prepared.page_number(index)})
}

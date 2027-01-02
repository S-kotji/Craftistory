use std::path::PathBuf;
use craftistory_core::{ProjectDatabase,publication::{PublicationScope,PrintConfig}};
use craftistory_pdf::{FontSet,export_project,write_new_pdf,PdfResult};
fn main()->PdfResult<()>{
    let mut args=std::env::args_os().skip(1);
    let db_path=PathBuf::from(args.next().ok_or("Usage: craftistory-pdf <project.cstory> <font-dir|system> <new.pdf> [A4|A5] [footer-family]")?);
    let font_dir=PathBuf::from(args.next().ok_or("Font directory required")?);
    let output=PathBuf::from(args.next().ok_or("Output required")?);
    let paper=args.next().unwrap_or_else(||"A4".into());
    let config=match paper.to_str(){Some("A4")=>PrintConfig::document_a4(),Some("A5")=>PrintConfig::book_a5(),_=>return Err("Unsupported paper".into())};
    let footer=args.next().unwrap_or_else(||"Noto Serif".into()).into_string().map_err(|_|"Footer family not UTF-8")?;
    let db=ProjectDatabase::open_read_only(db_path)?;
    let fonts=FontSet::load_local(if font_dir.as_os_str()=="system"{None}else{Some(font_dir.as_path())})?;
    #[cfg(feature="benchmark-reference")]
    let fonts={
        let mut f=fonts;
        if std::env::var_os("CRAFTISTORY_PDF_REFERENCE").is_some() || std::env::var_os("WORLDWRITER_PDF_REFERENCE").is_some(){f.use_reference_metrics();}
        f
    };
    let start=std::time::Instant::now();
    let pdf=export_project(&db,PublicationScope::All,config,&fonts,&footer)?;
    if std::env::var_os("CRAFTISTORY_PDF_METRICS").is_some() || std::env::var_os("WORLDWRITER_PDF_METRICS").is_some(){
        eprintln!("PDF export {:?} {:?}",start.elapsed(),fonts.shape_cache_stats());
    }
    write_new_pdf(&output,&pdf)?;
    println!("Saved {} bytes, {}.",pdf.len(),output.display());Ok(())
}

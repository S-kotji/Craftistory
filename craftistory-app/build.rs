fn main() {
    println!("cargo:rerun-if-changed=app-icon.rc");
    println!("cargo:rerun-if-changed=assets/Craftistory-Lotus.ico");
    println!("cargo:rerun-if-changed=assets/Craftistory-Project.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let outcome = embed_resource::compile("app-icon.rc", embed_resource::NONE);
        assert!(outcome == embed_resource::CompilationResult::Ok,
            "could not embed the Craftistory Windows icon: {outcome}");
    }
}

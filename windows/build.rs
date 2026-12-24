fn main() {
    println!("cargo:rustc-check-cfg=cfg(winsh_setup)");
    if env!("CARGO_PKG_NAME") == "winsh" {
        println!("cargo:rerun-if-env-changed=WINSH_SETUP_REFRESH");
        if let Ok(path) = std::env::var("WINSH_SETUP_REFRESH") {
            println!("cargo:rerun-if-changed={path}");
            println!("cargo:rustc-cfg=winsh_setup");
        }
    }
    println!("cargo:rerun-if-changed=../../windows/winsh.rc");
    println!("cargo:rerun-if-changed=../../windows/winsh.ico");
    embed_resource::compile_for(
        "../../windows/winsh.rc",
        [env!("CARGO_PKG_NAME")],
        embed_resource::ParamsIncludeDirs(["../../windows"]),
    )
    .manifest_required()
    .expect("could not embed the winsh application icon");
}

fn main() {
    let name = env!("CARGO_PKG_NAME");
    println!("cargo:rustc-check-cfg=cfg(winsh_setup)");
    if name == "winsh" {
        println!("cargo:rerun-if-env-changed=WINSH_SETUP_REFRESH");
        if let Ok(path) = std::env::var("WINSH_SETUP_REFRESH") {
            println!("cargo:rerun-if-changed={path}");
            println!("cargo:rustc-cfg=winsh_setup");
        }
    }
    println!("cargo:rerun-if-changed=../../windows/winsh.rc");
    println!("cargo:rerun-if-changed=../../windows/winsh.ico");
    let description = match name {
        "winsh" => "Winsh Shell",
        "winsh-terminal" => "Winsh Terminal",
        _ => unreachable!(),
    };
    let version = env!("CARGO_PKG_VERSION");
    let major = env!("CARGO_PKG_VERSION_MAJOR");
    let minor = env!("CARGO_PKG_VERSION_MINOR");
    let patch = env!("CARGO_PKG_VERSION_PATCH");
    let macros = [
        format!("WINSH_VERSION={major},{minor},{patch},0"),
        format!("WINSH_VERSION_TEXT=\"{version}\""),
        format!("WINSH_NAME=\"{name}\""),
        format!("WINSH_FILENAME=\"{name}.exe\""),
        format!("WINSH_DESCRIPTION=\"{description}\""),
    ];
    embed_resource::compile_for(
        "../../windows/winsh.rc",
        [name],
        embed_resource::ParamsMacrosAndIncludeDirs(macros, ["../../windows"]),
    )
    .manifest_required()
    .expect("could not embed the winsh icon and version information");
}

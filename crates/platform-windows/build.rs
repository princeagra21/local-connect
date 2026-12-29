fn main() {
    cc::Build::new()
        .cpp(true)
        .flag("/std:c++17")
        .flag("/EHsc")
        .flag("/utf-8")
        .define("UNICODE", None)
        .define("_UNICODE", None)
        .define("NOMINMAX", None)
        .file("src/codec.cpp")
        .file("src/system.cpp")
        .file("src/neighbors.cpp")
        .file("src/display.cpp")
        .file("src/window.cpp")
        .compile("lcwin");
    for name in [
        "ole32",
        "oleaut32",
        "uuid",
        "crypt32",
        "ws2_32",
        "iphlpapi",
        "dnsapi",
        "user32",
        "gdi32",
        "shell32",
        "advapi32",
        "d3d11",
        "dxgi",
        "wtsapi32",
        "dwmapi",
        "d2d1",
        "dwrite",
        "mfuuid",
        "wmcodecdspuuid",
        "strmiids",
    ] {
        println!("cargo:rustc-link-lib={name}");
    }
    println!("cargo:rerun-if-changed=src");
}

fn main() {
    println!("cargo:rustc-link-arg-bins=/entry:mainCRTStartup");
    println!("cargo:rustc-link-arg-bins=/subsystem:windows");
}

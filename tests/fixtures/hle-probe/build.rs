fn main() {
    println!("cargo:rustc-link-arg-cdylib=/DELAYLOAD:yasmani-probe-delayed.dll");
    println!("cargo:rustc-link-lib=delayimp");
}

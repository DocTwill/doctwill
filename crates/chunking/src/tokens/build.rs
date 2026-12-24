#[cfg(feature = "tokens")]
mod generate;

fn main() {
    println!("cargo::rerun-if-changed=src/tokens/build.rs");
    #[cfg(feature = "tokens")]
    generate::run();
}

// Rust 2021 | crates/app/build.rs | compiles the Slint UI | all targets
fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".to_string());
    slint_build::compile_with_config("ui/app.slint", config).expect("the Slint UI must compile");
}

fn main() {
    let style = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/main.slint", style).unwrap();
    winresource::WindowsResource::new()
        .set_icon("assets/major.ico")
        .set("ProductName", "Major")
        .set("FileDescription", "Major")
        .compile()
        .unwrap();
}

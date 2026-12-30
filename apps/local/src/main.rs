fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1).peekable();
    if matches!(args.peek().and_then(|a| a.to_str()), Some("--version" | "-V")) {
        println!("toa-viewer-local {} (TOA 0.3)", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    toa_viewer_serve::serve(args)
}

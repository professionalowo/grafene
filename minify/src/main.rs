use std::{env, error::Error, fs, path::Path};

use lightningcss::stylesheet::{MinifyOptions, ParserOptions, PrinterOptions, StyleSheet};
use oxc::{
    allocator::Allocator,
    codegen::{Codegen, CodegenOptions},
    minifier::{CompressOptions, MangleOptions, Minifier, MinifierOptions},
    parser::Parser,
    span::SourceType,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let dir = env::args_os()
        .nth(1)
        .ok_or("usage: grafene-minify <directory>")?;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let minify = match path.extension().and_then(|e| e.to_str()) {
            Some("js") => js,
            Some("css") => css,
            _ => continue,
        };
        minify_file(&path, minify).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn minify_file(path: &Path, minify: fn(&str) -> Result<String>) -> Result<()> {
    let source = fs::read_to_string(path)?;
    let minified = minify(&source)?;
    println!(
        "{}: {} -> {} bytes",
        path.display(),
        source.len(),
        minified.len()
    );
    Ok(fs::write(path, minified)?)
}

fn js(source: &str) -> Result<String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::unambiguous()).parse();
    if let Some(error) = parsed.diagnostics.first() {
        return Err(error.to_string().into());
    }
    let mut program = parsed.program;
    let options = MinifierOptions {
        mangle: Some(MangleOptions::default()),
        mangle_properties: None,
        compress: Some(CompressOptions::smallest()),
    };
    let minified = Minifier::new(options).minify(&allocator, &mut program);
    Ok(Codegen::new()
        .with_options(CodegenOptions::minify())
        .with_scoping(minified.scoping)
        .build(&program)
        .code)
}

fn css(source: &str) -> Result<String> {
    let mut sheet =
        StyleSheet::parse(source, ParserOptions::default()).map_err(|e| e.to_string())?;
    sheet
        .minify(MinifyOptions::default())
        .map_err(|e| e.to_string())?;
    let options = PrinterOptions {
        minify: true,
        ..PrinterOptions::default()
    };
    Ok(sheet.to_css(options)?.code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_keeps_exports_and_shortens_locals() {
        let out =
            js("export function open(address) {\n  // note\n  return address + 1;\n}").unwrap();
        assert!(out.contains("open") && !out.contains("address") && !out.contains("note"));
    }

    #[test]
    fn css_keeps_light_and_dark() {
        let out = css(":root { color-scheme: light dark; --c0: light-dark(#fff, #000); }").unwrap();
        assert!(out.contains("light-dark(") && out.contains("color-scheme:light dark"));
    }

    #[test]
    fn broken_files_are_errors() {
        assert!(js("let = = 1").is_err());
        assert!(css("a { color: red; } }").is_err());
    }
}

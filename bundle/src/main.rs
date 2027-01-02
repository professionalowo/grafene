mod error;
mod minify;

use error::{BundleError, FileError};
use minify::minify_file;
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};
use wasm_bindgen_cli_support::Bindgen;

const NAME: &str = "grafene_web";
/// Separate from the default, so Cargo can build the server at the same time
const TARGET_DIR: &str = "target/web";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// Runs in the root of the workspace
fn run() -> Result<(), BundleError> {
    let (release, out) = arguments().ok_or(BundleError::Usage)?;
    let wasm = compile(release)?;
    copy_static(&out)?;
    bind(&wasm, &out).map_err(BundleError::Bindgen)?;
    let script = out.join(format!("{NAME}.js"));
    append_start(&script).map_err(at(&script))?;
    if release {
        for path in files(&out)? {
            minify_file(&path).map_err(at(&path))?;
        }
    }
    Ok(())
}

fn arguments() -> Option<(bool, PathBuf)> {
    let mut args = env::args_os().skip(1).peekable();
    let release = args.next_if(|arg| arg == "--release").is_some();
    let out = args.next().filter(|out| !out.is_empty())?;
    args.next().is_none().then(|| (release, out.into()))
}

fn compile(release: bool) -> Result<PathBuf, BundleError> {
    let (profile, folder, locked) = if release {
        ("wasm", "wasm", Some("--locked"))
    } else {
        ("dev", "debug", None)
    };
    let status = Command::new("cargo")
        .args(["build", "--package", "grafene-web"])
        .args(["--target", "wasm32-unknown-unknown"])
        .args(["--target-dir", TARGET_DIR, "--profile", profile])
        .args(locked)
        .status()
        .map_err(BundleError::Cargo)?;
    if !status.success() {
        return Err(BundleError::Build(status));
    }
    let wasm = Path::new(TARGET_DIR).join("wasm32-unknown-unknown");
    Ok(wasm.join(folder).join("grafene-web.wasm"))
}

fn copy_static(out: &Path) -> Result<(), BundleError> {
    fs::create_dir_all(out).map_err(at(out))?;
    for path in files(Path::new("web/static"))? {
        if let Some(name) = path.file_name() {
            fs::copy(&path, out.join(name)).map_err(at(&path))?;
        }
    }
    Ok(())
}

fn bind(wasm: &Path, out: &Path) -> Result<(), anyhow::Error> {
    Bindgen::new()
        .input_path(wasm)
        .out_name(NAME)
        .web(true)?
        .omit_default_module_path(false)
        .generate(out)
}

/// The module starts itself, which saves the page a request
fn append_start(script: &Path) -> io::Result<()> {
    let start = fs::read("web/start.js")?;
    OpenOptions::new()
        .append(true)
        .open(script)?
        .write_all(&start)
}

fn files(dir: &Path) -> Result<Vec<PathBuf>, BundleError> {
    let entries = fs::read_dir(dir).map_err(at(dir))?;
    let paths = entries.map(|entry| Ok(entry?.path()));
    let paths: io::Result<Vec<_>> = paths.collect();
    let mut paths = paths.map_err(at(dir))?;
    paths.retain(|path| path.is_file());
    Ok(paths)
}

fn at<E: Into<FileError>>(path: &Path) -> impl FnOnce(E) -> BundleError {
    move |source| BundleError::File {
        path: path.to_owned(),
        source: source.into(),
    }
}

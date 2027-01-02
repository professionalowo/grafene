use lightningcss::error::{Error as CssError, MinifyErrorKind, PrinterErrorKind};
use oxc::diagnostics::OxcDiagnostic;
use std::{io, path::PathBuf, process::ExitStatus};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BundleError {
    #[error("usage: grafene-bundle [--release] <directory>")]
    Usage,
    #[error("cargo: {0}")]
    Cargo(#[source] io::Error),
    #[error("cargo build failed: {0}")]
    Build(ExitStatus),
    #[error("wasm-bindgen: {0:#}")]
    Bindgen(anyhow::Error),
    #[error("{}: {source}", path.display())]
    File { path: PathBuf, source: FileError },
}

#[derive(Debug, Error)]
pub enum FileError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Js(#[from] OxcDiagnostic),
    /// Only the message, because the original error borrows from the source
    #[error("{0}")]
    CssSyntax(String),
    #[error(transparent)]
    CssMinify(#[from] CssError<MinifyErrorKind>),
    #[error(transparent)]
    CssPrint(#[from] CssError<PrinterErrorKind>),
}

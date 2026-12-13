use codespan_reporting::{
    diagnostic::{Diagnostic, Label},
    files::SimpleFile,
    term::{self, Config as TermConfig},
};
use serde::de::DeserializeOwned;
use std::{error::Error, fmt, ops::Range, path::Path};
use toml_edit::Document;

/// A configuration problem rendered with the surrounding source lines.
///
/// This is the error [`Config::from_toml`](crate::Config::from_toml) returns. It prints as the
/// finished message, so show it to the user as is.
#[derive(Clone, Debug)]
pub struct RenderedDiagnostic(String);

impl RenderedDiagnostic {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for RenderedDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for RenderedDiagnostic {}

/// The parsed file a validator reports problems against.
pub(crate) struct SourceContext<'a> {
    path: &'a Path,
    document: &'a Document<String>,
}

impl<'a> SourceContext<'a> {
    pub(crate) fn new(document: &'a Document<String>, path: &'a Path) -> Self {
        Self { path, document }
    }

    /// Starts an error that points at the value of the field at `field`, such as
    /// `["database", "replica", "readonly"]`.
    pub(crate) fn error(&self, field: &[&str], message: impl fmt::Display) -> FieldError<'_> {
        let mut diagnostic = Diagnostic::error().with_message(message);
        if let Some(span) = self.span_of(field) {
            diagnostic = diagnostic.with_label(Label::primary((), span));
        }
        FieldError {
            context: self,
            diagnostic,
        }
    }

    /// Finds the span of the field, or of its closest ancestor when the field is not written in
    /// the file (for example, when it relies on a default).
    fn span_of(&self, field: &[&str]) -> Option<Range<usize>> {
        let mut item = self.document.as_item();
        let mut span = None;
        for key in field {
            let Some(next) = item.get(key) else { break };
            item = next;
            span = item.span().or(span);
        }
        span
    }
}

pub(crate) struct FieldError<'a> {
    context: &'a SourceContext<'a>,
    diagnostic: Diagnostic<()>,
}

impl FieldError<'_> {
    #[must_use]
    pub(crate) fn with_note(mut self, note: impl fmt::Display) -> Self {
        self.diagnostic = self.diagnostic.with_note(note.to_string());
        self
    }

    /// Always returns `Err`, so a validator can end a failing branch with `.emit()?`.
    pub(crate) fn emit(self) -> Result<(), RenderedDiagnostic> {
        let document = self.context.document;
        Err(render(self.context.path, document.raw(), &self.diagnostic))
    }
}

pub(crate) fn parse_document(
    source: &str,
    path: &Path,
) -> Result<Document<String>, RenderedDiagnostic> {
    Document::parse(source.to_owned()).map_err(|error| {
        let error = toml_edit::de::Error::from(error);
        render(path, source, &diagnostic_from(&error))
    })
}

pub(crate) fn deserialize<T: DeserializeOwned>(
    document: &Document<String>,
    path: &Path,
) -> Result<T, RenderedDiagnostic> {
    toml_edit::de::from_document(document.clone())
        .map_err(|error| render(path, document.raw(), &diagnostic_from(&error)))
}

fn diagnostic_from(error: &toml_edit::de::Error) -> Diagnostic<()> {
    let mut diagnostic = Diagnostic::error().with_message(error.message());
    if let Some(span) = error.span() {
        diagnostic = diagnostic.with_label(Label::primary((), span));
    }
    diagnostic
}

fn render(path: &Path, source: &str, diagnostic: &Diagnostic<()>) -> RenderedDiagnostic {
    let file = SimpleFile::new(path.to_string_lossy().into_owned(), source);
    let rendered = term::emit_into_string(&TermConfig::default(), &file, diagnostic)
        .expect("spans come from the parsed document, so rendering should succeed");
    RenderedDiagnostic(rendered)
}

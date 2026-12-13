use crate::diagnostic::{RenderedDiagnostic, SourceContext};

/// Checks a deserialized value for problems that the types alone cannot express.
///
/// Implementations report the first problem they find through [`SourceContext::error`], so the
/// message points at the line of the file that needs to change.
pub(crate) trait Validate {
    fn validate(&self, ctx: &SourceContext<'_>) -> Result<(), RenderedDiagnostic>;
}

impl<T: Validate> Validate for Option<T> {
    fn validate(&self, ctx: &SourceContext<'_>) -> Result<(), RenderedDiagnostic> {
        match self {
            Some(inner) => inner.validate(ctx),
            None => Ok(()),
        }
    }
}

//! Compile-time property consumption receipts.
//!
//! `PropReceipt` can only be constructed inside this module tree, so component
//! modules must obtain receipts from the target-specific emission helpers in
//! `emit::swiftui` / `emit::compose`.

use refinel_core::view_ir::{BindProp, ResolvedTypographySpec, StatefulProp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropReceipt {
    prop: &'static str,
}

impl PropReceipt {
    fn issue(prop: &'static str) -> Self {
        Self { prop }
    }

    pub fn prop_name(&self) -> &'static str {
        self.prop
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TypographyReceipt {
    pub size: PropReceipt,
    pub weight: PropReceipt,
    pub font: PropReceipt,
    pub color: PropReceipt,
    pub italic: PropReceipt,
    pub tabular_nums: PropReceipt,
    pub line_height: PropReceipt,
    pub letter_spacing: PropReceipt,
    pub underline: PropReceipt,
    pub strikethrough: PropReceipt,
    pub text_transform: PropReceipt,
}

fn stateful_issue<'a>(prop: &StatefulProp<'a>) -> PropReceipt {
    PropReceipt::issue(prop.name)
}

fn bind_issue<'a>(bind: &BindProp<'a>) -> PropReceipt {
    PropReceipt::issue(bind.name())
}

#[allow(dead_code)]
fn typography_issue<'a>(typo: &ResolvedTypographySpec<'a>) -> TypographyReceipt {
    TypographyReceipt {
        size: stateful_issue(&typo.size),
        weight: stateful_issue(&typo.weight),
        font: stateful_issue(&typo.font),
        color: stateful_issue(&typo.color),
        italic: stateful_issue(&typo.italic),
        tabular_nums: stateful_issue(&typo.tabular_nums),
        line_height: stateful_issue(&typo.line_height),
        letter_spacing: stateful_issue(&typo.letter_spacing),
        underline: stateful_issue(&typo.underline),
        strikethrough: stateful_issue(&typo.strikethrough),
        text_transform: stateful_issue(&typo.text_transform),
    }
}

pub mod swiftui {
    use super::{PropReceipt, TypographyReceipt, bind_issue, stateful_issue, typography_issue};
    use refinel_core::CompileError;
    use refinel_core::view_ir::{BindProp, ResolvedTypographySpec, StatefulProp};

    pub(crate) fn emit_prop_receipt<'a>(prop: &StatefulProp<'a>) -> PropReceipt {
        stateful_issue(prop)
    }

    pub(crate) fn emit_bind_receipt<'a>(bind: &BindProp<'a>) -> PropReceipt {
        bind_issue(bind)
    }

    #[allow(dead_code)]
    pub(crate) fn emit_typography_receipt<'a>(
        typo: &ResolvedTypographySpec<'a>,
    ) -> TypographyReceipt {
        typography_issue(typo)
    }

    #[allow(dead_code)]
    pub(crate) fn reject_unsupported_prop<'a>(
        prop: &StatefulProp<'a>,
        target: &str,
    ) -> Result<PropReceipt, CompileError> {
        if prop.is_present() {
            Err(CompileError::Internal(format!(
                "property ':{}' is not supported on target '{}'",
                prop.name, target
            )))
        } else {
            Ok(stateful_issue(prop))
        }
    }
}

pub mod compose {
    use super::{PropReceipt, TypographyReceipt, bind_issue, stateful_issue, typography_issue};
    use refinel_core::CompileError;
    use refinel_core::view_ir::{BindProp, ResolvedTypographySpec, StatefulProp};

    pub(crate) fn emit_prop_receipt<'a>(prop: &StatefulProp<'a>) -> PropReceipt {
        stateful_issue(prop)
    }

    pub(crate) fn emit_bind_receipt<'a>(bind: &BindProp<'a>) -> PropReceipt {
        bind_issue(bind)
    }

    #[allow(dead_code)]
    pub(crate) fn emit_typography_receipt<'a>(
        typo: &ResolvedTypographySpec<'a>,
    ) -> TypographyReceipt {
        typography_issue(typo)
    }

    #[allow(dead_code)]
    pub(crate) fn reject_unsupported_prop<'a>(
        prop: &StatefulProp<'a>,
        target: &str,
    ) -> Result<PropReceipt, CompileError> {
        if prop.is_present() {
            Err(CompileError::Internal(format!(
                "property ':{}' is not supported on target '{}'",
                prop.name, target
            )))
        } else {
            Ok(stateful_issue(prop))
        }
    }
}

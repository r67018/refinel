//! Single exhaustive property-target support matrix shared by verification and codegen.

use crate::ast::ViewKind;
use crate::schema::allowed_props_for_view;
use crate::target::TargetId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetSupport {
    Supported,
    Unsupported,
}

impl TargetSupport {
    pub const fn is_supported(self) -> bool {
        matches!(self, TargetSupport::Supported)
    }

    pub const fn is_unsupported(self) -> bool {
        matches!(self, TargetSupport::Unsupported)
    }
}

/// Returns whether `prop` on `kind` is supported by `target`.
///
/// Every [`ViewKind`] is enumerated explicitly so adding a new kind fails to
/// compile until its target support policy is decided.
pub fn prop_target_support(
    kind: ViewKind,
    prop: &str,
    in_state_override: bool,
    target: TargetId,
) -> TargetSupport {
    let prop_allowed = match kind {
        ViewKind::VStack
        | ViewKind::HStack
        | ViewKind::Box
        | ViewKind::ZStack
        | ViewKind::Grid
        | ViewKind::Text
        | ViewKind::Span
        | ViewKind::Button
        | ViewKind::TextField
        | ViewKind::TextArea
        | ViewKind::PasswordField
        | ViewKind::Image
        | ViewKind::Icon
        | ViewKind::Toggle
        | ViewKind::Checkbox
        | ViewKind::Slider
        | ViewKind::Select
        | ViewKind::DatePicker
        | ViewKind::Spinner
        | ViewKind::Divider
        | ViewKind::Spacer
        | ViewKind::Progress
        | ViewKind::Segmented
        | ViewKind::Stepper
        | ViewKind::Alert
        | ViewKind::Sheet
        | ViewKind::Dialog
        | ViewKind::Tabs
        | ViewKind::Tab
        | ViewKind::RadioGroup
        | ViewKind::Disclosure
        | ViewKind::DisclosureHeader
        | ViewKind::Option
        | ViewKind::Link
        | ViewKind::If
        | ViewKind::For => allowed_props_for_view(kind).contains(&prop),
    };
    let state_supported = match in_state_override {
        false => true,
        true => !matches!(prop, "bind"),
    };
    let target_supported = match target {
        TargetId::SwiftUi => match kind {
            ViewKind::VStack
            | ViewKind::HStack
            | ViewKind::Box
            | ViewKind::ZStack
            | ViewKind::Grid
            | ViewKind::Text
            | ViewKind::Span
            | ViewKind::Button
            | ViewKind::TextField
            | ViewKind::TextArea
            | ViewKind::PasswordField
            | ViewKind::Image
            | ViewKind::Icon
            | ViewKind::Toggle
            | ViewKind::Checkbox
            | ViewKind::Slider
            | ViewKind::Select
            | ViewKind::DatePicker
            | ViewKind::Spinner
            | ViewKind::Divider
            | ViewKind::Spacer
            | ViewKind::Progress
            | ViewKind::Segmented
            | ViewKind::Stepper
            | ViewKind::Alert
            | ViewKind::Sheet
            | ViewKind::Dialog
            | ViewKind::Tabs
            | ViewKind::Tab
            | ViewKind::RadioGroup
            | ViewKind::Disclosure
            | ViewKind::DisclosureHeader
            | ViewKind::Option
            | ViewKind::Link
            | ViewKind::If
            | ViewKind::For => true,
        },
        TargetId::Compose => match kind {
            ViewKind::VStack
            | ViewKind::HStack
            | ViewKind::Box
            | ViewKind::ZStack
            | ViewKind::Grid
            | ViewKind::Text
            | ViewKind::Span
            | ViewKind::Button
            | ViewKind::TextField
            | ViewKind::TextArea
            | ViewKind::PasswordField
            | ViewKind::Image
            | ViewKind::Icon
            | ViewKind::Toggle
            | ViewKind::Checkbox
            | ViewKind::Slider
            | ViewKind::Select
            | ViewKind::DatePicker
            | ViewKind::Spinner
            | ViewKind::Divider
            | ViewKind::Spacer
            | ViewKind::Progress
            | ViewKind::Segmented
            | ViewKind::Stepper
            | ViewKind::Alert
            | ViewKind::Sheet
            | ViewKind::Dialog
            | ViewKind::Tabs
            | ViewKind::Tab
            | ViewKind::RadioGroup
            | ViewKind::Disclosure
            | ViewKind::DisclosureHeader
            | ViewKind::Option
            | ViewKind::Link
            | ViewKind::If
            | ViewKind::For => true,
        },
    };
    if prop_allowed && state_supported && target_supported {
        TargetSupport::Supported
    } else {
        TargetSupport::Unsupported
    }
}

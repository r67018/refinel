//! Cross-platform component contract definitions shared across `Runtime`, SwiftUI, and Compose.

#[derive(Debug, Clone, Copy)]
pub enum ContractStep {
    Tap(&'static str),
    InputText {
        node_id: &'static str,
        value: &'static str,
    },
    Submit(&'static str),
    SetBool {
        state: &'static str,
        value: bool,
    },
    SetInt {
        state: &'static str,
        value: i64,
    },
    SetFloat {
        state: &'static str,
        value: f64,
    },
    SetString {
        state: &'static str,
        value: &'static str,
    },
    ExpectInt {
        state: &'static str,
        expected: i64,
    },
    ExpectFloat {
        state: &'static str,
        expected: f64,
        tolerance: f64,
    },
    ExpectBool {
        state: &'static str,
        expected: bool,
    },
    ExpectString {
        state: &'static str,
        expected: &'static str,
    },
    ExpectNodeExists(&'static str),
    ExpectNodeAbsent(&'static str),
    ToggleControl(&'static str),
    AdjustSlider {
        node_id: &'static str,
        value: f64,
    },
    StepBy {
        node_id: &'static str,
        delta: i64,
    },
    SelectChoice {
        node_id: &'static str,
        value: &'static str,
    },
    ConfirmAlert(&'static str),
    DismissOverlay(&'static str),
    ExpectNodePropString {
        node_id: &'static str,
        prop: &'static str,
        expected: &'static str,
    },
    ExpectNodePropBool {
        node_id: &'static str,
        prop: &'static str,
        expected: bool,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct ComponentContract {
    pub name: &'static str,
    pub rfl: &'static str,
    pub steps: &'static [ContractStep],
    pub swift_must_contain: &'static [&'static str],
    pub compose_must_contain: &'static [&'static str],
}

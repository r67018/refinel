//! Component-centric native code generation modules.
//!
//! Every built-in [`ViewKind`] is registered here with exhaustive `match` dispatch
//! across SwiftUI AST lowering, Compose AST lowering, and cross-platform contract
//! test registration.

pub mod box_zstack;
pub mod button;
pub mod checkbox;
pub mod control_flow;
pub mod date_picker;
pub mod disclosure;
pub mod divider;
pub mod grid;
pub mod hstack;
pub mod icon;
pub mod image;
pub mod link;
pub mod overlays;
pub mod password_field;
pub mod progress;
pub mod radio_group;
pub mod segmented;
pub mod select;
pub mod slider;
pub mod spacer;
pub mod spinner;
pub mod stepper;
pub mod tabs;
pub mod text;
pub mod text_area;
pub mod text_field;
pub mod toggle;
pub mod vstack;

use crate::component_trait::{ChildItemComponent, NativeComponent};
use crate::compose::ast::ComposeComponentOut;
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::ComponentContract;
use crate::swiftui::ast::SwiftComponentOut;
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::{NormalizedNode, ViewIrKind};

#[derive(Debug, Clone, Copy)]
pub struct ComponentRegistration {
    pub name: &'static str,
    pub kinds: &'static [ViewKind],
    pub contracts: &'static [ComponentContract],
}

fn reg<C: NativeComponent>(name: &'static str) -> ComponentRegistration {
    ComponentRegistration {
        name,
        kinds: C::KINDS,
        contracts: C::contract_tests(),
    }
}

fn reg_child<C: ChildItemComponent>(name: &'static str) -> ComponentRegistration {
    ComponentRegistration {
        name,
        kinds: C::KINDS,
        contracts: C::contract_tests(),
    }
}

pub fn all_registered_components() -> Vec<ComponentRegistration> {
    vec![
        reg::<vstack::VStackComponent>("vstack"),
        reg::<hstack::HStackComponent>("hstack"),
        reg::<box_zstack::BoxZStackComponent>("box_zstack"),
        reg::<grid::GridComponent>("grid"),
        reg::<text::TextComponent>("text"),
        reg_child::<text::SpanComponent>("span"),
        reg::<button::ButtonComponent>("button"),
        reg::<text_field::TextFieldComponent>("text_field"),
        reg::<text_area::TextAreaComponent>("text_area"),
        reg::<password_field::PasswordFieldComponent>("password_field"),
        reg::<image::ImageComponent>("image"),
        reg::<icon::IconComponent>("icon"),
        reg::<toggle::ToggleComponent>("toggle"),
        reg::<checkbox::CheckboxComponent>("checkbox"),
        reg::<slider::SliderComponent>("slider"),
        reg::<select::SelectComponent>("select"),
        reg_child::<select::OptionComponent>("option"),
        reg::<date_picker::DatePickerComponent>("date_picker"),
        reg::<spinner::SpinnerComponent>("spinner"),
        reg::<divider::DividerComponent>("divider"),
        reg::<spacer::SpacerComponent>("spacer"),
        reg::<progress::ProgressComponent>("progress"),
        reg::<segmented::SegmentedComponent>("segmented"),
        reg::<stepper::StepperComponent>("stepper"),
        reg_child::<overlays::AlertComponent>("alert"),
        reg_child::<overlays::SheetComponent>("sheet"),
        reg_child::<overlays::DialogComponent>("dialog"),
        reg::<tabs::TabsComponent>("tabs"),
        reg_child::<tabs::TabComponent>("tab"),
        reg::<radio_group::RadioGroupComponent>("radio_group"),
        reg::<disclosure::DisclosureComponent>("disclosure"),
        reg_child::<disclosure::DisclosureHeaderComponent>("disclosure_header"),
        reg::<link::LinkComponent>("link"),
        reg::<control_flow::IfComponent>("if"),
        reg::<control_flow::ForComponent>("for"),
    ]
}

pub fn dispatch_swiftui<'a>(
    node: &NormalizedNode<'a>,
    ctx: &mut SwiftLowerCtx<'_, 'a>,
) -> Result<SwiftComponentOut, CompileError> {
    match &node.kind {
        ViewIrKind::VStack(ir) => {
            vstack::VStackComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::HStack(ir) => {
            hstack::HStackComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Box(ir) | ViewIrKind::ZStack(ir) => {
            box_zstack::BoxZStackComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Grid(ir) => {
            grid::GridComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Text(ir) => {
            text::TextComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Button(ir) => {
            button::ButtonComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::TextField(ir) => {
            text_field::TextFieldComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::TextArea(ir) => {
            text_area::TextAreaComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::PasswordField(ir) => {
            password_field::PasswordFieldComponent::lower_swiftui(ir, node, ctx)
                .map(|(out, _receipt)| out)
        }
        ViewIrKind::Image(ir) => {
            image::ImageComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Icon(ir) => {
            icon::IconComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Toggle(ir) => {
            toggle::ToggleComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Checkbox(ir) => {
            checkbox::CheckboxComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Slider(ir) => {
            slider::SliderComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Select(ir) => {
            select::SelectComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::DatePicker(ir) => {
            date_picker::DatePickerComponent::lower_swiftui(ir, node, ctx)
                .map(|(out, _receipt)| out)
        }
        ViewIrKind::Spinner(ir) => {
            spinner::SpinnerComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Divider(ir) => {
            divider::DividerComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Spacer(ir) => {
            spacer::SpacerComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Progress(ir) => {
            progress::ProgressComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Segmented(ir) => {
            segmented::SegmentedComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Stepper(ir) => {
            stepper::StepperComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Tabs(ir) => {
            tabs::TabsComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::RadioGroup(ir) => {
            radio_group::RadioGroupComponent::lower_swiftui(ir, node, ctx)
                .map(|(out, _receipt)| out)
        }
        ViewIrKind::Disclosure(ir) => {
            disclosure::DisclosureComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Link(ir) => {
            link::LinkComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::If(ir) => {
            control_flow::IfComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::For(ir) => {
            control_flow::ForComponent::lower_swiftui(ir, node, ctx).map(|(out, _receipt)| out)
        }
    }
}

pub fn dispatch_compose<'a>(
    node: &NormalizedNode<'a>,
    ctx: &mut ComposeLowerCtx<'_, 'a>,
) -> Result<ComposeComponentOut, CompileError> {
    match &node.kind {
        ViewIrKind::VStack(ir) => {
            vstack::VStackComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::HStack(ir) => {
            hstack::HStackComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Box(ir) | ViewIrKind::ZStack(ir) => {
            box_zstack::BoxZStackComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Grid(ir) => {
            grid::GridComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Text(ir) => {
            text::TextComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Button(ir) => {
            button::ButtonComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::TextField(ir) => {
            text_field::TextFieldComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::TextArea(ir) => {
            text_area::TextAreaComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::PasswordField(ir) => {
            password_field::PasswordFieldComponent::lower_compose(ir, node, ctx)
                .map(|(out, _receipt)| out)
        }
        ViewIrKind::Image(ir) => {
            image::ImageComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Icon(ir) => {
            icon::IconComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Toggle(ir) => {
            toggle::ToggleComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Checkbox(ir) => {
            checkbox::CheckboxComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Slider(ir) => {
            slider::SliderComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Select(ir) => {
            select::SelectComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::DatePicker(ir) => {
            date_picker::DatePickerComponent::lower_compose(ir, node, ctx)
                .map(|(out, _receipt)| out)
        }
        ViewIrKind::Spinner(ir) => {
            spinner::SpinnerComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Divider(ir) => {
            divider::DividerComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Spacer(ir) => {
            spacer::SpacerComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Progress(ir) => {
            progress::ProgressComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Segmented(ir) => {
            segmented::SegmentedComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Stepper(ir) => {
            stepper::StepperComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Tabs(ir) => {
            tabs::TabsComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::RadioGroup(ir) => {
            radio_group::RadioGroupComponent::lower_compose(ir, node, ctx)
                .map(|(out, _receipt)| out)
        }
        ViewIrKind::Disclosure(ir) => {
            disclosure::DisclosureComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::Link(ir) => {
            link::LinkComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::If(ir) => {
            control_flow::IfComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
        ViewIrKind::For(ir) => {
            control_flow::ForComponent::lower_compose(ir, node, ctx).map(|(out, _receipt)| out)
        }
    }
}

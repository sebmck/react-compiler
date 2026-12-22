//! Prints element templates. Everything that depends on the format of the runtime's
//! `createTemplate` is in this file.
//!
//! ```js
//! const _template = createTemplate(type, (v, k) => element, holes);
//! ```
//!
//! A hole is `[path, kind, type, name]`. The path has two numbers for each level: the
//! position of the node, and how many nodes there are. On a level with a slot, that's 0
//! and the nodes after the slot have negative positions, counted from the end. For a slot,
//! the path is the one of its parent, and it has the number of nodes before it instead of
//! a name. The result is a function that creates an element from a key and the values of
//! the holes.

use oxc_allocator::{ArenaBox, ArenaVec};
use oxc_ast::ast as oxc;
use oxc_ast::builder::AstBuilder;
use oxc_span::SPAN;
use oxc_str::Ident;

use super::codegen_reactive_function::{
    ox_codegen_primitive_value, ox_number, ox_str, ox_string_requires_expr_container,
};
use crate::react_compiler_hir::element_template::{
    ElementTemplate, TemplateChild, TemplateElement, TemplateHole, TemplateHoleKind, TemplateValue,
};
use crate::react_compiler_hir::{FloatValue, PrimitiveValue};

/// The function of the runtime. It's in the same module as the memo cache, so that only
/// apps with compiled code load it.
pub const CREATE_TEMPLATE_NAME: &str = "createTemplate";

/// The parameters of the function that creates the normal element. Nothing else is in
/// scope there, because a template only has host elements and primitive values.
const VALUES: &str = "v";
const KEY: &str = "k";

/// The call that creates an element.
pub fn ox_codegen_template_element<'a>(
    ast: &AstBuilder<'a>,
    template: &ElementTemplate<'a>,
    key: Option<oxc::Expression<'a>>,
    values: ArenaVec<'a, oxc::ArrayExpressionElement<'a>>,
    span: oxc_span::Span,
) -> oxc::Expression<'a> {
    let key = key.unwrap_or_else(|| oxc::Expression::new_identifier(SPAN, "undefined", ast));
    oxc::Expression::new_call_expression(
        span,
        oxc::Expression::new_identifier(SPAN, template.name, ast),
        None,
        [
            oxc::Argument::from(key),
            oxc::Argument::from(oxc::Expression::new_array_expression(SPAN, values, ast)),
        ],
        false,
        ast,
    )
}

/// The module-level declaration of a template.
pub fn ox_codegen_template_declaration<'a>(
    ast: &AstBuilder<'a>,
    create_template: Ident<'a>,
    template: &ElementTemplate<'a>,
) -> oxc::Statement<'a> {
    let params = [VALUES, KEY].map(|name| {
        oxc::FormalParameter::new_plain(
            SPAN,
            oxc::BindingPattern::new_binding_identifier(SPAN, name, ast),
            ast,
        )
    });
    let render = oxc::Expression::new_arrow_function_expression(
        SPAN,
        false,
        None,
        oxc::FormalParameters::boxed(
            SPAN,
            oxc::FormalParameterKind::ArrowFormalParameters,
            params,
            None,
            ast,
        ),
        None,
        oxc::ArrowFunctionBody::from(oxc::Expression::JSXElement(element(
            ast,
            &template.root,
            true,
        ))),
        ast,
    );
    let holes = ArenaVec::from_iter_in(
        template.holes.iter().map(|item| oxc::ArrayExpressionElement::from(hole(ast, item))),
        ast,
    );
    // Bundlers can remove it together with the component.
    let create = oxc::Expression::new_call_expression_with_pure(
        SPAN,
        oxc::Expression::new_identifier(SPAN, create_template, ast),
        None,
        [
            oxc::Argument::from(string(ast, &template.root.tag)),
            oxc::Argument::from(render),
            oxc::Argument::from(oxc::Expression::new_array_expression(SPAN, holes, ast)),
        ],
        false,
        true,
        ast,
    );
    let declarator = oxc::VariableDeclarator::new(
        SPAN,
        oxc::BindingPattern::new_binding_identifier(SPAN, template.name, ast),
        None,
        Some(create),
        false,
        ast,
    );
    oxc::Statement::VariableDeclaration(oxc::VariableDeclaration::boxed(
        SPAN,
        oxc::VariableDeclarationKind::Const,
        [declarator],
        false,
        ast,
    ))
}

fn hole<'a>(ast: &AstBuilder<'a>, hole: &TemplateHole<'a>) -> oxc::Expression<'a> {
    let (kind, name) = match hole.kind {
        TemplateHoleKind::TextContent => (0, string(ast, "")),
        TemplateHoleKind::TextNode => (1, string(ast, "")),
        TemplateHoleKind::Attribute(name) => (2, string(ast, &name)),
        TemplateHoleKind::EventHandler(name) => (3, string(ast, &name)),
        TemplateHoleKind::Slot { position } => (4, integer(ast, position)),
    };
    let path = ArenaVec::from_iter_in(
        hole.path
            .iter()
            .flat_map(|step| [step.position, step.node_count.unwrap_or(0)])
            .map(|number| oxc::ArrayExpressionElement::from(integer(ast, number))),
        ast,
    );
    oxc::Expression::new_array_expression(
        SPAN,
        [
            oxc::ArrayExpressionElement::from(oxc::Expression::new_array_expression(
                SPAN, path, ast,
            )),
            oxc::ArrayExpressionElement::from(integer(ast, kind)),
            oxc::ArrayExpressionElement::from(string(ast, &hole.tag)),
            oxc::ArrayExpressionElement::from(name),
        ],
        ast,
    )
}

fn integer<'a>(ast: &AstBuilder<'a>, value: i32) -> oxc::Expression<'a> {
    ox_codegen_primitive_value(ast, &PrimitiveValue::Number(FloatValue::new(value.into())), SPAN)
}

fn string<'a>(ast: &AstBuilder<'a>, value: &str) -> oxc::Expression<'a> {
    oxc::Expression::new_string_literal(SPAN, ox_str(ast, value), None, ast)
}

fn element<'a>(
    ast: &AstBuilder<'a>,
    template: &TemplateElement<'a>,
    is_root: bool,
) -> ArenaBox<'a, oxc::JSXElement<'a>> {
    let mut attributes = ArenaVec::from_iter_in(
        template.attributes.iter().map(|item| attribute(ast, &item.name, item.value)),
        ast,
    );
    if is_root {
        let key = oxc::Expression::new_identifier(SPAN, KEY, ast);
        attributes.push(attribute_with_expression(ast, "key", key));
    }
    let mut children = ArenaVec::new_in(ast);
    for item in template.children.iter().flatten() {
        // Two texts in a row would be parsed as one, but React creates a node for each.
        let is_after_text = matches!(children.last(), Some(oxc::JSXChild::Text(_)));
        children.push(match item {
            TemplateChild::Element(item) => oxc::JSXChild::Element(element(ast, item, false)),
            TemplateChild::Value(value) => child(ast, *value, is_after_text),
        });
    }
    let tag = || oxc::JSXElementName::new_identifier(SPAN, template.tag, ast);
    let closing =
        template.children.is_some().then(|| oxc::JSXClosingElement::boxed(SPAN, tag(), ast));
    oxc::JSXElement::boxed(
        SPAN,
        oxc::JSXOpeningElement::boxed(SPAN, tag(), None, attributes, ast),
        children,
        closing,
        ast,
    )
}

fn attribute<'a>(
    ast: &AstBuilder<'a>,
    name: &str,
    value: TemplateValue<'a>,
) -> oxc::JSXAttributeItem<'a> {
    if let TemplateValue::Static(PrimitiveValue::String(text)) = value
        && text.as_str().is_some_and(|text| !ox_string_requires_expr_container(text))
    {
        return attribute_item(
            ast,
            name,
            oxc::JSXAttributeValue::new_string_literal(SPAN, text, None, ast),
        );
    }
    attribute_with_expression(ast, name, expression(ast, value))
}

fn attribute_with_expression<'a>(
    ast: &AstBuilder<'a>,
    name: &str,
    value: oxc::Expression<'a>,
) -> oxc::JSXAttributeItem<'a> {
    let value = oxc::JSXAttributeValue::new_expression_container(
        SPAN,
        oxc::JSXExpression::from(value),
        ast,
    );
    attribute_item(ast, name, value)
}

fn attribute_item<'a>(
    ast: &AstBuilder<'a>,
    name: &str,
    value: oxc::JSXAttributeValue<'a>,
) -> oxc::JSXAttributeItem<'a> {
    let name = oxc::JSXAttributeName::new_identifier(SPAN, ox_str(ast, name), ast);
    oxc::JSXAttributeItem::new_attribute(SPAN, name, Some(value), ast)
}

fn child<'a>(
    ast: &AstBuilder<'a>,
    value: TemplateValue<'a>,
    is_after_text: bool,
) -> oxc::JSXChild<'a> {
    if !is_after_text
        && let TemplateValue::Static(PrimitiveValue::String(text)) = value
        && let Some(text) = text.as_str()
        && !text.is_empty()
        && !text.contains(['<', '>', '&', '{', '}', '\n', '\r'])
    {
        return oxc::JSXChild::new_text(SPAN, ox_str(ast, text), None, ast);
    }
    oxc::JSXChild::new_expression_container(
        SPAN,
        oxc::JSXExpression::from(expression(ast, value)),
        ast,
    )
}

fn expression<'a>(ast: &AstBuilder<'a>, value: TemplateValue<'a>) -> oxc::Expression<'a> {
    match value {
        TemplateValue::Static(value) => ox_codegen_primitive_value(ast, &value, SPAN),
        TemplateValue::Hole(index) => oxc::Expression::new_computed_member_expression(
            SPAN,
            oxc::Expression::new_identifier(SPAN, VALUES, ast),
            ox_number(ast, index as f64, SPAN),
            false,
            ast,
        ),
    }
}

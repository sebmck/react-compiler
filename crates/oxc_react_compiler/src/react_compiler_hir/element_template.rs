//! Element templates: host elements split into what never changes and its values.
//!
//! An Oxc extension, see `react_compiler_optimization::element_templates`. A template
//! is the tag of a `JsxExpression` whose attributes are the values of its holes, so
//! passes treat it like any other element.

use oxc_allocator::{ArenaBox, ArenaVec};
use oxc_str::Ident;

use super::PrimitiveValue;

#[derive(Debug)]
pub struct ElementTemplate<'a> {
    /// The module-level binding that creates elements from this template.
    pub name: Ident<'a>,
    pub root: TemplateElement<'a>,
    /// In the order in which the values are evaluated.
    pub holes: ArenaVec<'a, TemplateHole<'a>>,
}

#[derive(Debug)]
pub struct TemplateElement<'a> {
    pub tag: Ident<'a>,
    pub attributes: ArenaVec<'a, TemplateAttribute<'a>>,
    /// `None` for an element that closes itself.
    pub children: Option<ArenaVec<'a, TemplateChild<'a>>>,
}

#[derive(Debug)]
pub struct TemplateAttribute<'a> {
    pub name: Ident<'a>,
    pub value: TemplateValue<'a>,
}

#[derive(Debug, Clone, Copy)]
pub enum TemplateValue<'a> {
    Static(PrimitiveValue<'a>),
    /// Index into [`ElementTemplate::holes`].
    Hole(usize),
}

#[derive(Debug)]
pub enum TemplateChild<'a> {
    Element(ArenaBox<'a, TemplateElement<'a>>),
    Value(TemplateValue<'a>),
}

/// Where a value goes.
#[derive(Debug)]
pub struct TemplateHole<'a> {
    /// The way from the root to the node, one step for each level.
    pub path: ArenaVec<'a, TemplatePathStep>,
    pub kind: TemplateHoleKind<'a>,
    /// The tag of the element that has the attribute or the text.
    pub tag: Ident<'a>,
}

#[derive(Debug, Clone, Copy)]
pub struct TemplatePathStep {
    pub position: u32,
    /// How many nodes there are on this level.
    pub node_count: u32,
}

#[derive(Debug, Clone, Copy)]
pub enum TemplateHoleKind<'a> {
    /// The only child of an element.
    TextContent,
    /// A text node with siblings.
    TextNode,
    Attribute(Ident<'a>),
    EventHandler(Ident<'a>),
}

//! Splits host elements into templates and their values.
//!
//! Unlike the TS implementation, this turns
//!
//! ```jsx
//! return <li title={id}><b>{name}</b></li>;
//! ```
//!
//! into a module-level template and an element that only has the values:
//!
//! ```js
//! const _template = createTemplate("li", (v, k) => <li title={v[0]} key={k}><b>{v[1]}</b></li>, …);
//! return _template(undefined, [id, name]);
//! ```
//!
//! React can then copy the DOM nodes and only compare the values. A template can always
//! be turned back into the normal element, which the runtime does for values that don't
//! fit their hole. So this only has to be right about what's static, not about types.
//!
//! It runs before reactive scopes are inferred. Otherwise each nested element has a scope
//! of its own already.
//!
//! This pass is conditional on `env.config.enable_element_templates` (defaults to false).

use std::mem::replace;

use oxc_allocator::{ArenaBox, ArenaVec};
use oxc_str::Ident;
use rustc_hash::{FxHashMap, FxHashSet};

use super::dead_code_elimination;
use super::hoist_jsx_prop_literals::is_macro_tag_name;
use crate::react_compiler_hir::element_template::{
    ElementTemplate, TemplateAttribute, TemplateChild, TemplateElement, TemplateHole,
    TemplateHoleKind, TemplatePathStep, TemplateValue,
};
use crate::react_compiler_hir::environment::Environment;
use crate::react_compiler_hir::object_shape::{BUILT_IN_ARRAY_ID, BUILT_IN_JSX_ID};
use crate::react_compiler_hir::visitors::{
    each_instruction_operand_ids, each_terminal_operand_ids,
};
use crate::react_compiler_hir::{
    FunctionId, HirFunction, IdentifierId, IdentifierName, InstructionId, InstructionValue,
    JsxAttribute, JsxTag, Place, PrimitiveValue, Terminal, Type,
};
use crate::react_compiler_ssa::enter_ssa::placeholder_function;
use crate::scope::ScopeResolver;

/// Elements that React creates, updates or hydrates in a special way.
const SPECIAL_TAGS: &[&str] = &[
    "audio",
    "base",
    "body",
    "details",
    "dialog",
    "embed",
    "foreignObject",
    "form",
    "head",
    "html",
    "iframe",
    "image",
    "img",
    "input",
    "link",
    "math",
    "meta",
    "noscript",
    "object",
    "option",
    "script",
    "select",
    "source",
    "style",
    "svg",
    "template",
    "textarea",
    "title",
    "track",
    "video",
];

/// Attributes that need the element to have a fiber, or that aren't attributes.
const SPECIAL_ATTRIBUTES: &[&str] = &[
    "autoFocus",
    "children",
    "contentEditable",
    "dangerouslySetInnerHTML",
    "formAction",
    "innerHTML",
    "is",
    "onBeforeInput",
    "onBeforeInputCapture",
    "onBeforeToggle",
    "onChange",
    "onChangeCapture",
    "onError",
    "onLoad",
    "onMouseEnter",
    "onMouseLeave",
    "onPointerEnter",
    "onPointerLeave",
    "onScroll",
    "onScrollCapture",
    "onScrollEnd",
    "onScrollEndCapture",
    "onSelect",
    "onSelectCapture",
    "onToggle",
    "popover",
    "ref",
    "suppressContentEditableWarning",
    "suppressHydrationWarning",
];

pub fn element_templates<'a>(
    func: &mut HirFunction<'a>,
    env: &mut Environment<'a>,
    scope: &ScopeResolver<'_>,
) {
    let nested: Vec<FunctionId> = func
        .instructions
        .iter()
        .filter_map(|instr| match &instr.value {
            InstructionValue::FunctionExpression { lowered_func, .. }
            | InstructionValue::ObjectMethod { lowered_func, .. } => Some(lowered_func.func),
            _ => None,
        })
        .collect();
    for id in nested {
        let mut inner = replace(&mut env.functions[id], placeholder_function(env.allocator));
        element_templates(&mut inner, env, scope);
        env.functions[id] = inner;
    }

    let values = FunctionValues::new(func, env);
    let mut templates = TemplateFinder::new(func, env, &values).find();
    if templates.is_empty() {
        return;
    }
    // Names follow the order in the source.
    templates.sort_unstable_by_key(|(root, _)| func.instructions[root.index()].id);
    for (root, TemplateParts { element, holes, attributes, .. }) in templates {
        let name = env.generate_globally_unique_identifier_name(Some("template"), Some(scope));
        let template: &'a ElementTemplate<'a> = env.allocator.alloc(ElementTemplate {
            name,
            root: element,
            holes: ArenaVec::from_iter_in(holes, &env.allocator),
        });
        let InstructionValue::JsxExpression { tag, props, children, .. } =
            &mut func.instructions[root.index()].value
        else {
            unreachable!("a template replaces an element")
        };
        *tag = JsxTag::Template(template);
        *props = ArenaVec::from_iter_in(attributes, &env.allocator);
        *children = None;
    }
    // What was nested in the elements is part of their templates now.
    dead_code_elimination(func, env);
}

/// Where the values of a function come from.
struct FunctionValues {
    instructions: FxHashMap<IdentifierId, InstructionId>,
    /// The value that's stored in a variable.
    stored: FxHashMap<IdentifierId, IdentifierId>,
    phis: FxHashMap<IdentifierId, Vec<IdentifierId>>,
    use_counts: FxHashMap<IdentifierId, u32>,
}

impl FunctionValues {
    fn new(func: &HirFunction<'_>, env: &Environment<'_>) -> Self {
        let mut values = Self {
            instructions: FxHashMap::default(),
            stored: FxHashMap::default(),
            phis: FxHashMap::default(),
            use_counts: FxHashMap::default(),
        };
        for block in func.body.blocks.values() {
            for phi in &block.phis {
                let operands: Vec<_> =
                    phi.operands.values().map(|place| place.identifier).collect();
                values.count_uses(&operands);
                values.phis.insert(phi.place.identifier, operands);
            }
            for &id in &block.instructions {
                let instr = &func.instructions[id.index()];
                values.instructions.insert(instr.lvalue.identifier, id);
                if let InstructionValue::StoreLocal { lvalue, value, .. } = &instr.value {
                    values.stored.insert(lvalue.place.identifier, value.identifier);
                }
                values.count_uses(&each_instruction_operand_ids(instr, env));
            }
            values.count_uses(&each_terminal_operand_ids(&block.terminal));
        }
        values
    }

    fn count_uses(&mut self, ids: &[IdentifierId]) {
        for id in ids {
            *self.use_counts.entry(*id).or_default() += 1;
        }
    }

    fn is_used_once(&self, id: IdentifierId) -> bool {
        self.use_counts.get(&id) == Some(&1)
    }

    /// The values that `id` can be, without looking into other variables than those that
    /// only exist to have this value.
    fn sources(&self, func: &HirFunction<'_>, id: IdentifierId) -> Vec<IdentifierId> {
        if let Some(operands) = self.phis.get(&id) {
            return operands.clone();
        }
        if let Some(value) = self.stored.get(&id) {
            return vec![*value];
        }
        match self.instructions.get(&id).map(|instr| &func.instructions[instr.index()].value) {
            Some(
                InstructionValue::LoadLocal { place, .. }
                | InstructionValue::TypeCastExpression { value: place, .. },
            ) => vec![place.identifier],
            _ => Vec::new(),
        }
    }
}

/// Finds the elements that only React gets to see. `element.props` of a template isn't
/// what's in the JSX, so nothing else may have the element: no other code in this function,
/// and no component that gets it as a prop.
struct TemplateFinder<'b, 'a> {
    func: &'b HirFunction<'a>,
    env: &'b Environment<'a>,
    values: &'b FunctionValues,
    /// Elements with something in them that can't be in a template.
    unsupported: FxHashSet<InstructionId>,
}

impl<'b, 'a> TemplateFinder<'b, 'a> {
    fn new(
        func: &'b HirFunction<'a>,
        env: &'b Environment<'a>,
        values: &'b FunctionValues,
    ) -> Self {
        Self { func, env, values, unsupported: FxHashSet::default() }
    }

    fn find(mut self) -> Vec<(InstructionId, TemplateParts<'a>)> {
        let mut pending: Vec<IdentifierId> = self
            .func
            .body
            .blocks
            .values()
            .filter_map(|block| match &block.terminal {
                Terminal::Return { value, .. } => Some(value.identifier),
                _ => None,
            })
            .collect();
        let mut seen = FxHashSet::default();
        let mut templates = Vec::new();
        while let Some(id) = pending.pop() {
            if !self.values.is_used_once(id) || !seen.insert(id) {
                continue;
            }
            let instr = self.values.instructions.get(&id).copied();
            match instr.map(|instr| &self.func.instructions[instr.index()].value) {
                Some(InstructionValue::JsxExpression {
                    tag: JsxTag::Builtin(tag),
                    children,
                    ..
                }) => {
                    let instr = instr.expect("it has a value");
                    if let Some(template) = self.build(instr) {
                        pending.extend(template.slotted.iter().copied());
                        templates.push((instr, template));
                    } else if !matches!(tag.name.as_str(), "svg" | "math")
                        && !is_macro_tag_name(&tag.name, self.env)
                    {
                        // React only copies nodes that are HTML.
                        pending.extend(children.iter().flatten().map(|place| place.identifier));
                    }
                }
                Some(InstructionValue::JsxFragment { children, .. }) => {
                    pending.extend(children.iter().map(|place| place.identifier));
                }
                _ => pending.extend(self.values.sources(self.func, id)),
            }
        }
        templates
    }

    fn build(&mut self, root: InstructionId) -> Option<TemplateParts<'a>> {
        // What's in it was looked at already, as a part of the element around it.
        if self.unsupported.contains(&root) {
            return None;
        }
        TemplateBuilder {
            func: self.func,
            env: self.env,
            values: self.values,
            unsupported: &mut self.unsupported,
            holes: Vec::new(),
        }
        .build(root)
    }
}

struct TemplateParts<'a> {
    element: TemplateElement<'a>,
    holes: Vec<TemplateHole<'a>>,
    /// The key if there is one, and the values of the holes.
    attributes: Vec<JsxAttribute<'a>>,
    /// The values in slots. Only React gets to see them, so they can be templates too.
    slotted: Vec<IdentifierId>,
}

struct PendingHole<'a> {
    values: Vec<JsxAttribute<'a>>,
    path: Vec<TemplatePathStep>,
    kind: TemplateHoleKind<'a>,
    tag: Ident<'a>,
}

struct TemplateBuilder<'b, 'a> {
    func: &'b HirFunction<'a>,
    env: &'b Environment<'a>,
    values: &'b FunctionValues,
    unsupported: &'b mut FxHashSet<InstructionId>,
    holes: Vec<PendingHole<'a>>,
}

impl<'a> TemplateBuilder<'_, 'a> {
    /// Returns `None` if the element can't be a template, or if that isn't worth it.
    fn build(&mut self, root: InstructionId) -> Option<TemplateParts<'a>> {
        let mut key = None;
        let element = self.element(root, &mut Vec::new(), Some(&mut key))?;
        let has_nested_element = element.children.as_ref().is_some_and(|children| {
            children.iter().any(|child| matches!(child, TemplateChild::Element(_)))
        });
        if !has_nested_element {
            return None;
        }
        let mut holes = Vec::with_capacity(self.holes.len());
        let mut attributes: Vec<JsxAttribute<'a>> = key.into_iter().collect();
        let mut slotted = Vec::new();
        for hole in self.holes.drain(..) {
            if matches!(hole.kind, TemplateHoleKind::Slot { .. }) {
                slotted.extend(hole.values.iter().filter_map(|value| match value {
                    JsxAttribute::Attribute { place, .. } => Some(place.identifier),
                    JsxAttribute::SpreadAttribute { .. } => None,
                }));
            }
            let value_count = hole.values.len();
            attributes.extend(hole.values);
            holes.push(TemplateHole {
                path: ArenaVec::from_iter_in(hole.path, &self.env.allocator),
                kind: hole.kind,
                tag: hole.tag,
                value_count,
            });
        }
        Some(TemplateParts { element, holes, attributes, slotted })
    }

    /// `key` is only there for the root. Another element with a key can't be in a template.
    fn element(
        &mut self,
        id: InstructionId,
        path: &mut Vec<TemplatePathStep>,
        mut key: Option<&mut Option<JsxAttribute<'a>>>,
    ) -> Option<TemplateElement<'a>> {
        let InstructionValue::JsxExpression { tag: JsxTag::Builtin(tag), props, children, .. } =
            &self.func.instructions[id.index()].value
        else {
            return None;
        };
        let tag = tag.name;
        if !tag.starts_with(|c: char| c.is_ascii_lowercase())
            || !tag.chars().all(|c| c.is_ascii_alphanumeric())
            || SPECIAL_TAGS.contains(&tag.as_str())
            || is_macro_tag_name(&tag, self.env)
        {
            return None;
        }

        let mut attributes: Vec<TemplateAttribute<'a>> = Vec::with_capacity(props.len());
        for prop in props {
            let JsxAttribute::Attribute { name, place, .. } = prop else {
                return None;
            };
            if *name == "key" {
                let key = key.as_deref_mut()?;
                // The key is evaluated before the values.
                if key.is_some() || (!self.holes.is_empty() && !self.is_static(place)) {
                    return None;
                }
                *key = Some(*prop);
                continue;
            }
            if name.contains(':')
                || SPECIAL_ATTRIBUTES.contains(&name.as_str())
                || attributes.iter().any(|other| other.name == *name)
            {
                return None;
            }
            let value = match self.static_value(place) {
                Some(_) if name.starts_with("on") => return None,
                Some(value) => TemplateValue::Static(value),
                None => {
                    let is_event = name
                        .strip_prefix("on")
                        .is_some_and(|event| event.starts_with(|c: char| c.is_ascii_uppercase()));
                    let kind = if is_event {
                        TemplateHoleKind::EventHandler(*name)
                    } else {
                        TemplateHoleKind::Attribute(*name)
                    };
                    self.hole(*prop, path.clone(), kind, tag)
                }
            };
            attributes.push(TemplateAttribute { name: *name, value });
        }

        let children = match children {
            Some(children) => {
                let children = self.children(children, path, tag);
                if children.is_none() {
                    self.unsupported.insert(id);
                    return None;
                }
                children
            }
            None => None,
        };
        Some(TemplateElement {
            tag,
            attributes: ArenaVec::from_iter_in(attributes, &self.env.allocator),
            children,
        })
    }

    /// Returns `None` if more than one slot would be needed, or if one could change what
    /// happens to elements with a key.
    fn children(
        &mut self,
        places: &[Place],
        path: &mut Vec<TemplatePathStep>,
        tag: Ident<'a>,
    ) -> Option<ArenaVec<'a, TemplateChild<'a>>> {
        let first_hole = self.holes.len();
        let depth = path.len();
        let mut children = ArenaVec::with_capacity_in(places.len(), &self.env.allocator);
        let mut node_count = 0;
        let mut slot_position = None;
        // The hole for the value right before this one.
        let mut previous: Option<usize> = None;
        for place in places {
            if let Some(value) = self.static_value(place) {
                if creates_node(value) {
                    node_count += 1;
                    previous = None;
                }
                children.push(TemplateChild::Value(TemplateValue::Static(value)));
                continue;
            }

            path.push(TemplatePathStep { position: node_count, node_count: None });
            let element = self.nested_element(place, path);
            path.pop();
            if let Some(element) = element {
                node_count += 1;
                previous = None;
                children
                    .push(TemplateChild::Element(ArenaBox::new_in(element, &self.env.allocator)));
                continue;
            }

            // The name isn't printed. Passes and codegen only need the value.
            let value = JsxAttribute::Attribute {
                name: Ident::from("children"),
                name_span: None,
                place: *place,
            };
            let needs_slot = self.needs_slot(place.identifier);
            if let Some(index) = previous {
                let hole = &mut self.holes[index];
                let is_slot = matches!(hole.kind, TemplateHoleKind::Slot { .. });
                if is_slot || needs_slot {
                    // Values next to a slot are a part of it, because the server can't
                    // tell apart where one text ends and the next one starts.
                    if !is_slot {
                        if slot_position.is_some() {
                            return None;
                        }
                        node_count -= 1;
                        slot_position = Some(node_count);
                        hole.kind = TemplateHoleKind::Slot { position: node_count };
                        hole.path.truncate(depth);
                    }
                    hole.values.push(value);
                    continue;
                }
            }
            previous = Some(self.holes.len());
            let hole = if needs_slot {
                if slot_position.is_some() {
                    return None;
                }
                slot_position = Some(node_count);
                let kind = TemplateHoleKind::Slot { position: node_count };
                self.hole(value, path.clone(), kind, tag)
            } else if places.len() == 1 {
                self.hole(value, path.clone(), TemplateHoleKind::TextContent, tag)
            } else {
                let mut path = path.clone();
                path.push(TemplatePathStep { position: node_count, node_count: None });
                node_count += 1;
                self.hole(value, path, TemplateHoleKind::TextNode, tag)
            };
            children.push(TemplateChild::Value(hole));
        }
        if self.can_move_into_fragment(first_hole, depth) {
            return None;
        }
        // Only known now that all of them were visited.
        for hole in &mut self.holes[first_hole..] {
            let Some(step) = hole.path.get_mut(depth) else { continue };
            match slot_position {
                None => step.node_count = Some(node_count),
                Some(slot) if step.position >= slot => step.position -= node_count,
                Some(_) => {}
            }
        }
        Some(children)
    }

    /// Values that share a slot get a fragment, which is a list of its own for React. If
    /// another child could be an element, it could move there with its key, and would lose
    /// its state.
    fn can_move_into_fragment(&self, first_hole: usize, depth: usize) -> bool {
        let children = || self.holes[first_hole..].iter();
        children().any(|hole| {
            matches!(hole.kind, TemplateHoleKind::Slot { .. })
                && hole.path.len() == depth
                && hole.values.len() > 1
        }) && children().any(|hole| {
            matches!(hole.kind, TemplateHoleKind::TextNode)
                && hole.path.len() == depth + 1
                && !hole.values.iter().all(|value| self.is_primitive(value))
        })
    }

    fn is_primitive(&self, value: &JsxAttribute<'a>) -> bool {
        let JsxAttribute::Attribute { place, .. } = value else { return false };
        matches!(self.env.types[self.env.identifiers[place.identifier].type_], Type::Primitive)
    }

    /// Returns `None` if it isn't an element, or if it can't be a part of this template.
    fn nested_element(
        &mut self,
        place: &Place,
        path: &mut Vec<TemplatePathStep>,
    ) -> Option<TemplateElement<'a>> {
        let instr = *self.values.instructions.get(&place.identifier)?;
        if !self.values.is_used_once(place.identifier) || self.unsupported.contains(&instr) {
            return None;
        }
        let hole_count = self.holes.len();
        let element = self.element(instr, path, None);
        if element.is_none() {
            self.holes.truncate(hole_count);
        }
        element
    }

    fn hole(
        &mut self,
        value: JsxAttribute<'a>,
        path: Vec<TemplatePathStep>,
        kind: TemplateHoleKind<'a>,
        tag: Ident<'a>,
    ) -> TemplateValue<'a> {
        self.holes.push(PendingHole { values: vec![value], path, kind, tag });
        TemplateValue::Hole(self.holes.len() - 1)
    }

    fn is_static(&self, place: &Place) -> bool {
        self.static_value(place).is_some()
    }

    fn static_value(&self, place: &Place) -> Option<PrimitiveValue<'a>> {
        let instr = self.values.instructions.get(&place.identifier)?;
        match &self.func.instructions[instr.index()].value {
            InstructionValue::Primitive { value, .. } => Some(*value),
            InstructionValue::JSXText { value, .. } => Some(PrimitiveValue::String(*value)),
            _ => None,
        }
    }

    fn loads_property(&self, id: IdentifierId, names: &[&str]) -> bool {
        self.values.instructions.get(&id).is_some_and(|instr| {
            matches!(
                &self.func.instructions[instr.index()].value,
                InstructionValue::PropertyLoad { property, .. }
                    if names.iter().any(|name| property.is_string(name))
            )
        })
    }

    /// Whether this can be an element or a list. The runtime would turn a template that has
    /// it as a text back into elements every time.
    fn needs_slot(&self, id: IdentifierId) -> bool {
        let mut pending = vec![id];
        let mut seen = FxHashSet::default();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            // Nothing is known about what a component gets, but these are rarely a text.
            if matches!(self.env.identifiers[id].name, Some(IdentifierName::Named(name)) if name == "children")
            {
                return true;
            }
            if let Type::Object { shape_id: Some(shape) } =
                &self.env.types[self.env.identifiers[id].type_]
                && (*shape == BUILT_IN_JSX_ID || *shape == BUILT_IN_ARRAY_ID)
            {
                return true;
            }
            if let Some(instr) = self.values.instructions.get(&id)
                && matches!(
                    self.func.instructions[instr.index()].value,
                    InstructionValue::JsxExpression { .. }
                        | InstructionValue::JsxFragment { .. }
                        | InstructionValue::ArrayExpression { .. }
                )
            {
                return true;
            }
            if self.loads_property(id, &["children"]) {
                return true;
            }
            // The type of a list that comes from a prop isn't known.
            if let Some(instr) = self.values.instructions.get(&id)
                && let InstructionValue::MethodCall { property, .. } =
                    &self.func.instructions[instr.index()].value
                && self.loads_property(property.identifier, &["map", "flatMap"])
            {
                return true;
            }
            pending.extend(self.values.sources(self.func, id));
        }
        false
    }
}

fn creates_node(value: PrimitiveValue<'_>) -> bool {
    match value {
        PrimitiveValue::Null | PrimitiveValue::Undefined | PrimitiveValue::Boolean(_) => false,
        PrimitiveValue::String(text) => text.as_str() != Some(""),
        PrimitiveValue::Number(_) | PrimitiveValue::BigInt { .. } => true,
    }
}

//! Keeps the Action of an async function known after an `await`.
//!
//! In `startTransition(async () => { await save(); setDone(true); })`, React can't know
//! which Action `setDone` belongs to, because browsers have no `AsyncContext` yet. This
//! turns the function into
//!
//! ```js
//! async () => {
//!   const _action = captureAction();
//!   try {
//!     resumeAction(_action, await pauseAction(_action, save()));
//!     setDone(true);
//!   } finally {
//!     pauseAction(_action);
//!   }
//! }
//! ```
//!
//! - `captureAction` reads the current Action. It's called before the first `await`, while
//!   the caller's Action is still the current one. So every async function can do this for
//!   itself, and nothing has to be known about the functions it calls.
//! - `pauseAction` clears the Action if the function set it. The part before the first
//!   `await` belongs to the caller, so nothing is cleared there.
//! - `resumeAction` sets the Action if the function was paused. It's also called where an
//!   error of an `await` ends up.
//!
//! Functions with something that can pause in a way that isn't handled are left alone:
//! async generators, `await using`, and jumps out of a `for await` loop to a label. So is
//! code with `"use server"`, which doesn't run in the browser.

use oxc::allocator::{Allocator, ArenaVec, TakeIn};
use oxc::ast::ast::*;
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{Visit, VisitMut, walk, walk_mut};
use oxc::span::SPAN;
use oxc::syntax::scope::ScopeFlags;
use rustc_hash::FxHashSet;

const RUNTIME_MODULE: &str = "react/compiler-runtime";

/// Returns whether anything changed.
pub fn transform_async_actions<'a>(allocator: &'a Allocator, program: &mut Program<'a>) -> bool {
    if has_use_server(&program.directives) {
        return false;
    }
    let mut names = UsedNames::default();
    names.visit_program(program);
    let ast = AstBuilder::from_program(allocator, program);
    let [context, capture, pause, resume] =
        ["_action", "_captureAction", "_pauseAction", "_resumeAction"]
            .map(|name| names.unique(allocator, name));
    let mut transform = AsyncActions {
        ast,
        names: RuntimeNames { context, capture, pause, resume },
        functions: Vec::new(),
        has_changed: false,
    };
    transform.visit_program(program);
    if transform.has_changed {
        let import = transform.runtime_import(program.source_type.is_module());
        program.body.insert(0, import);
    }
    transform.has_changed
}

fn has_use_server(directives: &[Directive<'_>]) -> bool {
    directives.iter().any(|directive| directive.directive.as_str() == "use server")
}

#[derive(Default)]
struct UsedNames<'a>(FxHashSet<&'a str>);

impl<'a> UsedNames<'a> {
    fn unique(&self, allocator: &'a Allocator, name: &'static str) -> &'a str {
        if !self.0.contains(name) {
            return name;
        }
        let mut index = 2;
        loop {
            let candidate = format!("{name}{index}");
            if !self.0.contains(candidate.as_str()) {
                return allocator.alloc_str(&candidate);
            }
            index += 1;
        }
    }
}

impl<'a> Visit<'a> for UsedNames<'a> {
    fn visit_binding_identifier(&mut self, it: &BindingIdentifier<'a>) {
        self.0.insert(it.name.as_str());
    }

    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        self.0.insert(it.name.as_str());
    }
}

/// What a function does itself, without the functions in it.
#[derive(Default)]
struct PauseFinder<'a> {
    pauses: bool,
    is_unsupported: bool,
    /// The labels that a jump can go to without leaving a `for await` loop.
    labels: Vec<&'a str>,
    is_in_loop: bool,
}

impl<'a> PauseFinder<'a> {
    fn jump(&mut self, label: Option<&LabelIdentifier<'a>>) {
        if let Some(label) = label
            && self.is_in_loop
            && !self.labels.contains(&label.name.as_str())
        {
            self.is_unsupported = true;
        }
    }
}

impl<'a> Visit<'a> for PauseFinder<'a> {
    fn visit_function(&mut self, _: &Function<'a>, _: ScopeFlags) {}

    fn visit_arrow_function_expression(&mut self, _: &ArrowFunctionExpression<'a>) {}

    fn visit_await_expression(&mut self, it: &AwaitExpression<'a>) {
        self.pauses = true;
        walk::walk_await_expression(self, it);
    }

    fn visit_variable_declaration(&mut self, it: &VariableDeclaration<'a>) {
        if it.kind == VariableDeclarationKind::AwaitUsing {
            self.is_unsupported = true;
        }
        walk::walk_variable_declaration(self, it);
    }

    fn visit_labeled_statement(&mut self, it: &LabeledStatement<'a>) {
        self.labels.push(it.label.name.as_str());
        walk::walk_labeled_statement(self, it);
        self.labels.pop();
    }

    fn visit_break_statement(&mut self, it: &BreakStatement<'a>) {
        self.jump(it.label.as_ref());
    }

    fn visit_continue_statement(&mut self, it: &ContinueStatement<'a>) {
        self.jump(it.label.as_ref());
    }

    fn visit_for_of_statement(&mut self, it: &ForOfStatement<'a>) {
        if !it.r#await {
            walk::walk_for_of_statement(self, it);
            return;
        }
        self.pauses = true;
        self.visit_for_statement_left(&it.left);
        self.visit_expression(&it.right);
        let labels = std::mem::take(&mut self.labels);
        let was_in_loop = std::mem::replace(&mut self.is_in_loop, true);
        self.visit_statement(&it.body);
        self.labels = labels;
        self.is_in_loop = was_in_loop;
    }
}

struct RuntimeNames<'a> {
    context: &'a str,
    capture: &'a str,
    pause: &'a str,
    resume: &'a str,
}

struct AsyncActions<'a> {
    ast: AstBuilder<'a>,
    names: RuntimeNames<'a>,
    /// For each function around the current node, how often it paused so far. `None` if it
    /// stays as it is.
    functions: Vec<Option<u32>>,
    has_changed: bool,
}

impl<'a> AsyncActions<'a> {
    fn runtime_call(&self, name: &'a str, value: Option<Expression<'a>>) -> Expression<'a> {
        let ast = &self.ast;
        let context = Expression::new_identifier(SPAN, self.names.context, ast);
        let arguments =
            ArenaVec::from_iter_in(std::iter::once(context).chain(value).map(Argument::from), ast);
        let callee = Expression::new_identifier(SPAN, name, ast);
        Expression::new_call_expression(SPAN, callee, None, arguments, false, ast)
    }

    fn runtime_statement(&self, name: &'a str) -> Statement<'a> {
        Statement::new_expression_statement(SPAN, self.runtime_call(name, None), &self.ast)
    }

    /// `try { … } finally { pauseAction(_action); }`
    fn pause_after(&self, statements: ArenaVec<'a, Statement<'a>>) -> Statement<'a> {
        let ast = &self.ast;
        Statement::new_try_statement(
            SPAN,
            BlockStatement::boxed(SPAN, statements, ast),
            None,
            Some(BlockStatement::boxed(SPAN, [self.runtime_statement(self.names.pause)], ast)),
            ast,
        )
    }

    fn pauses(&self) -> Option<u32> {
        self.functions.last().copied().flatten()
    }

    fn count_pause(&mut self) {
        if let Some(Some(count)) = self.functions.last_mut() {
            *count += 1;
        }
    }

    fn enter(&mut self, is_async: bool, is_generator: bool, body: Option<&FunctionBody<'a>>) {
        let is_changed = is_async
            && !is_generator
            && body.is_some_and(|body| {
                let mut finder = PauseFinder::default();
                finder.visit_function_body(body);
                finder.pauses && !finder.is_unsupported && !has_use_server(&body.directives)
            });
        self.functions.push(is_changed.then_some(0));
    }

    fn change_body(&mut self, body: &mut FunctionBody<'a>) {
        let ast = &self.ast;
        let capture = Expression::new_call_expression(
            SPAN,
            Expression::new_identifier(SPAN, self.names.capture, ast),
            None,
            [],
            false,
            ast,
        );
        let context = VariableDeclarator::new(
            SPAN,
            BindingPattern::new_binding_identifier(SPAN, self.names.context, ast),
            None,
            Some(capture),
            false,
            ast,
        );
        let declaration = Statement::VariableDeclaration(VariableDeclaration::boxed(
            SPAN,
            VariableDeclarationKind::Const,
            [context],
            false,
            ast,
        ));
        let statements = body.statements.take_in(ast);
        let statements = self.pause_after(statements);
        body.statements.push(declaration);
        body.statements.push(statements);
        self.has_changed = true;
    }

    fn runtime_import(&self, is_module: bool) -> Statement<'a> {
        let ast = &self.ast;
        let names = [
            ("captureAction", self.names.capture),
            ("pauseAction", self.names.pause),
            ("resumeAction", self.names.resume),
        ];
        if is_module {
            let specifiers = ArenaVec::from_iter_in(
                names.map(|(imported, local)| {
                    ImportDeclarationSpecifier::new_import_specifier(
                        SPAN,
                        ModuleExportName::new_identifier_name(SPAN, imported, ast),
                        BindingIdentifier::new(SPAN, local, ast),
                        ImportOrExportKind::Value,
                        ast,
                    )
                }),
                ast,
            );
            return Statement::ImportDeclaration(ImportDeclaration::boxed(
                SPAN,
                Some(specifiers),
                StringLiteral::new(SPAN, RUNTIME_MODULE, None, ast),
                None,
                None,
                ImportOrExportKind::Value,
                ast,
            ));
        }
        let properties = ArenaVec::from_iter_in(
            names.map(|(imported, local)| {
                BindingProperty::new(
                    SPAN,
                    PropertyKey::new_static_identifier(SPAN, imported, ast),
                    BindingPattern::new_binding_identifier(SPAN, local, ast),
                    false,
                    ast,
                )
            }),
            ast,
        );
        let require = Expression::new_call_expression(
            SPAN,
            Expression::new_identifier(SPAN, "require", ast),
            None,
            [Argument::new_string_literal(SPAN, RUNTIME_MODULE, None, ast)],
            false,
            ast,
        );
        let declarator = VariableDeclarator::new(
            SPAN,
            BindingPattern::new_object_pattern(SPAN, properties, None, ast),
            None,
            Some(require),
            false,
            ast,
        );
        Statement::VariableDeclaration(VariableDeclaration::boxed(
            SPAN,
            VariableDeclarationKind::Const,
            [declarator],
            false,
            ast,
        ))
    }
}

impl<'a> VisitMut<'a> for AsyncActions<'a> {
    fn visit_function(&mut self, it: &mut Function<'a>, flags: ScopeFlags) {
        self.enter(it.r#async, it.generator, it.body.as_deref());
        walk_mut::walk_function(self, it, flags);
        if self.functions.pop().flatten().is_some()
            && let Some(body) = &mut it.body
        {
            self.change_body(body);
        }
    }

    fn visit_arrow_function_expression(&mut self, it: &mut ArrowFunctionExpression<'a>) {
        // `async () => await a` needs a body.
        if it.r#async && !matches!(it.body, ArrowFunctionBody::FunctionBody(_)) {
            let mut finder = PauseFinder::default();
            finder.visit_arrow_function_body(&it.body);
            if finder.pauses {
                let ast = &self.ast;
                let expression = it.body.to_expression_mut().take_in(ast);
                let statement = Statement::new_return_statement(SPAN, Some(expression), ast);
                it.body = ArrowFunctionBody::FunctionBody(FunctionBody::boxed(
                    SPAN,
                    [],
                    [statement],
                    ast,
                ));
            }
        }
        let body = match &it.body {
            ArrowFunctionBody::FunctionBody(body) => Some(&**body),
            _ => None,
        };
        self.enter(it.r#async, false, body);
        walk_mut::walk_arrow_function_expression(self, it);
        if self.functions.pop().flatten().is_some()
            && let ArrowFunctionBody::FunctionBody(body) = &mut it.body
        {
            self.change_body(body);
        }
    }

    fn visit_expression(&mut self, it: &mut Expression<'a>) {
        walk_mut::walk_expression(self, it);
        if self.pauses().is_some()
            && let Expression::AwaitExpression(expression) = it
        {
            let value = expression.argument.take_in(&self.ast);
            expression.argument = self.runtime_call(self.names.pause, Some(value));
            let value = it.take_in(&self.ast);
            *it = self.runtime_call(self.names.resume, Some(value));
            self.count_pause();
        }
    }

    fn visit_try_statement(&mut self, it: &mut TryStatement<'a>) {
        let before = self.pauses();
        self.visit_block_statement(&mut it.block);
        // An `await` that throws ends up here, without `resumeAction` around it.
        let in_block = self.pauses();
        if let Some(handler) = &mut it.handler {
            self.visit_catch_clause(handler);
            if before != in_block {
                let statement = self.runtime_statement(self.names.resume);
                handler.body.body.insert(0, statement);
            }
        }
        let in_handler = self.pauses();
        if let Some(finalizer) = &mut it.finalizer {
            self.visit_block_statement(finalizer);
            if before != in_handler {
                let statement = self.runtime_statement(self.names.resume);
                finalizer.body.insert(0, statement);
            }
        }
    }

    fn visit_statement(&mut self, it: &mut Statement<'a>) {
        walk_mut::walk_statement(self, it);
        if self.pauses().is_some()
            && let Statement::ForOfStatement(statement) = it
            && statement.r#await
        {
            // The loop pauses before each item, and when it ends.
            let ast = &self.ast;
            let iterable = statement.right.take_in(ast);
            statement.right = self.runtime_call(self.names.pause, Some(iterable));
            let body = statement.body.take_in(ast);
            let body = self.pause_after(ArenaVec::from_value_in(body, ast));
            statement.body = Statement::new_block_statement(
                SPAN,
                [self.runtime_statement(self.names.resume), body],
                ast,
            );
            let statement = it.take_in(ast);
            *it = Statement::new_block_statement(
                SPAN,
                [statement, self.runtime_statement(self.names.resume)],
                ast,
            );
            self.count_pause();
        }
    }
}

//! python source to skeleton

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use ruff_python_ast::token::TokenKind;
use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{self as ast, Number, Operator, Stmt};
use ruff_python_parser::{Mode, ParseOptions, parse_unchecked};
use ruff_text_size::{Ranged, TextRange};

use crate::docstring;
use crate::ir::{
    Args, Bind, Class, Expr, FnKind, Func, Handler, Ignore, Import, Module, Node, Raised, Truth,
};
use crate::know::Level;

/// boil a file's source down to its skeleton
///
/// a file with syntax errors still gives one, of whatever the parser recovered
pub fn extract(name: &str, path: &Path, source: String, external: bool, depth: u8) -> Module {
    let is_package = path.file_stem().is_some_and(|stem| stem == "__init__");
    let parsed = parse_unchecked(&source, ParseOptions::from(Mode::Module));

    let mut walker = Walker {
        module: name,
        is_package,
        funcs: vec![func(
            "<module>",
            "<module>",
            TextRange::default(),
            None,
            None,
        )],
        classes: Vec::new(),
        handled: Vec::new(),
        current: 0,
        class: None,
        caught: Vec::new(),
        facts: Vec::new(),
        statement: TextRange::default(),
        lazy: HashMap::new(),
    };

    if let ast::Mod::Module(tree) = parsed.syntax() {
        // a function may use a lazy import written further down, so they're found first
        let mut lazy = Lazy(Vec::new());
        lazy.visit_body(&tree.body);
        for statement in lazy.0 {
            walker.lazy_imports(statement);
        }

        let mut body = Vec::new();
        walker.statements(&tree.body, &mut body);
        walker.funcs[0].body = body;
    }

    let mut lines = vec![0];
    lines.extend(
        source
            .match_indices('\n')
            .map(|(offset, _)| offset as u32 + 1),
    );

    let mut module = Module {
        name: name.into(),
        path: path.into(),
        is_package,
        external,
        depth,
        source: String::new(),
        lines,
        funcs: walker.funcs,
        classes: walker.classes,
        ignores: BTreeMap::new(),
        level: None,
        handled: walker.handled,
    };

    for token in parsed
        .tokens()
        .iter()
        .filter(|token| token.kind() == TokenKind::Comment)
    {
        comment(&mut module, &source[token.range()], token.range());
    }

    module.source = source;
    module
}

/// read a `# ra: ...` or `# raiseattention: ...` comment, in any case
fn comment(module: &mut Module, text: &str, at: TextRange) {
    let text = text.trim_start_matches('#').trim();
    let lower = text.to_lowercase();

    // lowercasing ascii keeps every offset where it was, so the classes keep their case
    let Some(prefix) = ["raiseattention:", "ra:"]
        .into_iter()
        .find(|prefix| lower.starts_with(prefix))
    else {
        return;
    };
    let directive = text[prefix.len()..].trim();
    let lower = directive.to_lowercase();

    if let Some(level) = Level::parse(&lower) {
        module.level = Some(level);
    } else if lower.starts_with("ignore") {
        let rest = &directive["ignore".len()..];

        let mut ignore = Ignore {
            at,
            ..Ignore::default()
        };
        match rest
            .trim()
            .strip_prefix('[')
            .and_then(|rest| rest.split_once(']'))
        {
            Some((classes, _)) => {
                ignore.classes = classes
                    .split(',')
                    .map(|class| class.trim().into())
                    .collect()
            }
            None => ignore.bare = true,
        }

        module
            .ignores
            .insert(module.line(at.start().to_u32()), ignore);
    }
}

fn func(
    name: &str,
    qualname: &str,
    def: TextRange,
    class: Option<u32>,
    parent: Option<u32>,
) -> Func {
    Func {
        name: name.into(),
        qualname: qualname.into(),
        def,
        class,
        parent,
        kind: FnKind::Plain,
        returns: None,
        declared: Vec::new(),
        locals: HashMap::new(),
        body: Vec::new(),
    }
}

struct Walker<'a> {
    module: &'a str,
    is_package: bool,
    funcs: Vec<Func>,
    classes: Vec<Class>,
    handled: Vec<Expr>,
    /// the function whose body is being walked
    current: u32,
    /// the class whose body is being walked, if we're directly in one
    class: Option<u32>,
    /// the names enclosing handlers bound their exceptions to
    caught: Vec<String>,
    statement: TextRange,
    /// what the checks around the code being walked make sure of
    facts: Vec<Fact>,
    /// names the module binds with `lazy import`, and what each imports when it's first used
    lazy: HashMap<String, Import>,
}

impl Walker<'_> {
    fn bind(&mut self, name: &str, bind: Bind) {
        // a name in a class body is an attribute, not a variable its methods can see
        match self.class {
            Some(class) => {
                let attrs = &mut self.classes[class as usize].attrs;
                attrs
                    .entry(name.into())
                    .or_default()
                    .push((self.current, bind));
            }
            None => self.funcs[self.current as usize]
                .locals
                .entry(name.into())
                .or_default()
                .push(bind),
        }
    }

    /// bind every name in an assignment target to nothing we can follow
    fn bind_opaque(&mut self, target: &ast::Expr) {
        match target {
            ast::Expr::Name(name) => self.bind(&name.id, Bind::Opaque),
            ast::Expr::Tuple(tuple) => tuple
                .elts
                .iter()
                .for_each(|element| self.bind_opaque(element)),
            ast::Expr::List(list) => list
                .elts
                .iter()
                .for_each(|element| self.bind_opaque(element)),
            ast::Expr::Starred(starred) => self.bind_opaque(&starred.value),
            _ => {}
        }
    }

    /// bind a loop's target to one of what it goes over: `for x in xs`, `for x in sorted(xs)`,
    /// `for i, x in enumerate(xs)`
    fn bind_each(&mut self, target: &ast::Expr, values: &ast::Expr) {
        let wrapped = |call: &ast::ExprCall, names: &[&str]| {
            matches!(call.func.as_ref(), ast::Expr::Name(name) if names.contains(&name.id.as_str()))
                && call.arguments.args.len() == 1
                && !call.arguments.args[0].is_starred_expr()
        };

        // the same things, in another order or container
        let mut values = values;
        while let ast::Expr::Call(call) = values
            && wrapped(
                call,
                &["sorted", "reversed", "list", "tuple", "set", "frozenset"],
            )
        {
            values = &call.arguments.args[0];
        }

        match (target, values) {
            (ast::Expr::Name(name), values) => {
                self.bind(&name.id, Bind::Value(Expr::Each(Box::new(lower(values)))));
            }
            (ast::Expr::Tuple(pair), ast::Expr::Call(call))
                if pair.elts.len() == 2 && wrapped(call, &["enumerate"]) =>
            {
                self.bind_opaque(&pair.elts[0]);
                self.bind_each(&pair.elts[1], &call.arguments.args[0]);
            }
            (target, _) => self.bind_opaque(target),
        }
    }

    /// bind an assignment's target to its value, or to its annotation if it has one
    fn assign(&mut self, target: &ast::Expr, bind: Bind) {
        match target {
            ast::Expr::Name(name) => self.bind(&name.id, bind),

            // self.x = value, in a method
            ast::Expr::Attribute(attribute) => {
                let class = self.funcs[self.current as usize].class;
                let on_self = matches!(attribute.value.as_ref(), ast::Expr::Name(name) if name.id.as_str() == "self");

                if let (Some(class), true) = (class, on_self) {
                    let attrs = &mut self.classes[class as usize].attrs;
                    attrs
                        .entry(attribute.attr.id.to_string())
                        .or_default()
                        .push((self.current, bind));
                }
            }

            _ => self.bind_opaque(target),
        }
    }

    /// what each name a module-level `lazy import` binds will import
    fn lazy_imports(&mut self, statement: &Stmt) {
        match statement {
            Stmt::Import(import) => {
                for alias in &import.names {
                    let module = alias.name.id.as_str();
                    let name = alias.asname.as_ref().map_or_else(
                        || module.split('.').next().unwrap_or(module),
                        |name| name.id.as_str(),
                    );

                    self.lazy.entry(name.into()).or_insert(Import {
                        module: module.into(),
                        name: None,
                    });
                }
            }
            Stmt::ImportFrom(import) => {
                let module = self.absolute(
                    import.module.as_ref().map(|module| module.id.as_str()),
                    import.level,
                );

                for alias in &import.names {
                    let name = alias.asname.as_ref().unwrap_or(&alias.name).id.as_str();
                    self.lazy.entry(name.into()).or_insert(Import {
                        module: module.clone(),
                        name: Some(alias.name.id.to_string()),
                    });
                }
            }
            _ => {}
        }
    }

    /// what a lazily imported name imports, if reading it here reads the module's lazy
    /// binding: not a local of the function or the class, and not bound again since
    fn lazy_import(&self, name: &str) -> Option<&Import> {
        let import = self.lazy.get(name)?;

        if let Some(class) = self.class
            && self.classes[class as usize].attrs.contains_key(name)
        {
            return None;
        }

        let mut index = Some(self.current);
        while let Some(current) = index
            && current != 0
        {
            let function = &self.funcs[current as usize];
            if function.locals.contains_key(name) {
                return None;
            }
            index = function.parent;
        }

        let module = self.funcs[0].locals.get(name);
        let imported =
            module.is_none_or(|binds| binds.iter().all(|bind| matches!(bind, Bind::Import(_))));
        (imported && (self.current != 0 || module.is_some())).then_some(import)
    }

    fn expression(&mut self, expression: &ast::Expr, out: &mut Vec<Node>) {
        Expressions { walker: self, out }.visit_expr(expression);
    }

    fn statements(&mut self, body: &[Stmt], out: &mut Vec<Node>) {
        let depth = self.facts.len();

        for (index, statement) in body.iter().enumerate() {
            self.statement(statement, out);

            // `if not a.is_relative_to(b): return` makes sure of it for the rest of the block
            if let Stmt::If(stmt) = statement
                && stmt.elif_else_clauses.is_empty()
                && matches!(
                    stmt.body.last(),
                    Some(Stmt::Return(_) | Stmt::Raise(_) | Stmt::Continue(_) | Stmt::Break(_))
                )
            {
                let rest = Touches::of_statements(&body[index + 1..]);
                let mut facts = Vec::new();
                facts_of(&stmt.test, false, &mut facts);
                self.facts
                    .extend(facts.into_iter().filter(|fact| rest.keeps(fact)));
            }
        }

        self.facts.truncate(depth);
    }

    /// walk a block with what a check made sure of, less what the block undoes
    fn guarded(&mut self, test: &ast::Expr, truth: bool, body: &[Stmt], out: &mut Vec<Node>) {
        let depth = self.facts.len();
        let touches = Touches::of_statements(body);

        let mut facts = Vec::new();
        facts_of(test, truth, &mut facts);
        self.facts
            .extend(facts.into_iter().filter(|fact| touches.keeps(fact)));

        self.statements(body, out);
        self.facts.truncate(depth);
    }

    fn statement(&mut self, statement: &Stmt, out: &mut Vec<Node>) {
        self.statement = statement.range();

        match statement {
            Stmt::FunctionDef(def) => self.function(def, out),
            Stmt::ClassDef(def) => self.class(def, out),

            Stmt::Assign(assign) => {
                self.expression(&assign.value, out);

                for target in &assign.targets {
                    self.expression_targets(target, out);
                    self.assign(target, Bind::Value(lower(&assign.value)));
                }
            }

            Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    self.expression(value, out);
                }
                self.assign(&assign.target, Bind::Annot(annotation(&assign.annotation)));
            }

            Stmt::AugAssign(assign) => {
                self.expression(&assign.target, out);
                self.expression(&assign.value, out);
            }

            Stmt::For(stmt) => {
                self.statement = stmt.iter.range();
                self.expression(&stmt.iter, out);
                self.bind_each(&stmt.target, &stmt.iter);

                // `for path in base.glob("*")`: each path is under base
                let depth = self.facts.len();
                let body = Touches::of_statements(&stmt.body);
                self.facts
                    .extend(listed(&stmt.target, &stmt.iter).filter(|fact| body.keeps(fact)));
                self.statements(&stmt.body, out);
                self.facts.truncate(depth);

                self.statements(&stmt.orelse, out);
            }

            Stmt::While(stmt) => {
                self.statement = stmt.test.range();
                self.expression(&stmt.test, out);
                self.guarded(&stmt.test, true, &stmt.body, out);
                self.statements(&stmt.orelse, out);
            }

            Stmt::If(stmt) => {
                self.statement = stmt.test.range();
                self.expression(&stmt.test, out);
                self.guarded(&stmt.test, true, &stmt.body, out);

                // each later clause runs only when every test before it was false
                let depth = self.facts.len();
                let mut before: &ast::Expr = &stmt.test;
                for clause in &stmt.elif_else_clauses {
                    let rest = Touches::of_clauses(clause, &stmt.elif_else_clauses);
                    let mut facts = Vec::new();
                    facts_of(before, false, &mut facts);
                    self.facts
                        .extend(facts.into_iter().filter(|fact| rest.keeps(fact)));

                    match &clause.test {
                        Some(test) => {
                            self.statement = test.range();
                            self.expression(test, out);
                            self.guarded(test, true, &clause.body, out);
                            before = test;
                        }
                        None => self.statements(&clause.body, out),
                    }
                }
                self.facts.truncate(depth);
            }

            Stmt::Match(stmt) => {
                self.statement = stmt.subject.range();
                self.expression(&stmt.subject, out);

                for case in &stmt.cases {
                    if let Some(guard) = &case.guard {
                        self.expression(guard, out);
                    }
                    self.statements(&case.body, out);
                }
            }

            Stmt::With(stmt) => self.with(stmt, out),
            Stmt::Try(stmt) => self.attempt(stmt, out),
            Stmt::Raise(stmt) => self.raise(stmt, out),

            Stmt::Import(import) => {
                for alias in &import.names {
                    let module = alias.name.id.as_str();

                    // `import a.b` binds a, `import a.b as c` binds c to a.b
                    match &alias.asname {
                        Some(name) => self.bind(
                            &name.id,
                            Bind::Import(Import {
                                module: module.into(),
                                name: None,
                            }),
                        ),
                        None => {
                            let root = module.split('.').next().unwrap_or(module);
                            self.bind(
                                root,
                                Bind::Import(Import {
                                    module: root.into(),
                                    name: None,
                                }),
                            );
                        }
                    }
                }
            }

            Stmt::ImportFrom(import) => {
                let module = self.absolute(
                    import.module.as_ref().map(|module| module.id.as_str()),
                    import.level,
                );

                for alias in &import.names {
                    let name = alias.asname.as_ref().unwrap_or(&alias.name).id.as_str();
                    let import = Import {
                        module: module.clone(),
                        name: Some(alias.name.id.to_string()),
                    };

                    self.bind(name, Bind::Import(import));
                }
            }

            Stmt::Return(stmt) => {
                if let Some(value) = &stmt.value {
                    self.expression(value, out);
                }
            }

            Stmt::Expr(stmt) => self.expression(&stmt.value, out),
            Stmt::Assert(stmt) => self.expression(&stmt.test, out),

            Stmt::Delete(stmt) => {
                for target in &stmt.targets {
                    self.expression(target, out);
                }
            }

            _ => {}
        }
    }

    /// walk the parts of an assignment target that run code: `a[f()] = 1`, `g().x = 1`
    fn expression_targets(&mut self, target: &ast::Expr, out: &mut Vec<Node>) {
        match target {
            ast::Expr::Subscript(subscript) => {
                self.expression(&subscript.value, out);
                self.expression(&subscript.slice, out);
            }
            ast::Expr::Attribute(attribute) => self.expression(&attribute.value, out),
            ast::Expr::Tuple(tuple) => tuple
                .elts
                .iter()
                .for_each(|element| self.expression_targets(element, out)),
            _ => {}
        }
    }

    /// the absolute name of a `from ... import` module, relative or not
    fn absolute(&self, module: Option<&str>, level: u32) -> String {
        if level == 0 {
            return module.unwrap_or("").into();
        }

        // one dot is the module's own package, and each further dot is a package up
        let mut package: Vec<&str> = self.module.split('.').collect();
        if !self.is_package {
            package.pop();
        }
        package.truncate(package.len().saturating_sub(level as usize - 1));
        package.extend(module);

        package.join(".")
    }

    fn function(&mut self, def: &ast::StmtFunctionDef, out: &mut Vec<Node>) {
        let mut kind = FnKind::Plain;

        // decorators and defaults run where the function is defined
        for decorator in &def.decorator_list {
            self.statement = decorator.range();
            self.expression(&decorator.expression, out);

            let lowered = lower(&decorator.expression);
            match lowered.last() {
                Some("property" | "cached_property" | "setter" | "getter" | "deleter") => {
                    kind = FnKind::Property
                }
                Some("staticmethod") => kind = FnKind::Static,
                Some("classmethod") => kind = FnKind::ClassMethod,

                // @app.exception_handler(SomeError): the framework catches SomeError for everyone
                Some("exception_handler") => {
                    if let ast::Expr::Call(call) = &decorator.expression {
                        self.handled.extend(call.arguments.args.iter().map(lower));
                    }
                }
                _ => {}
            }
        }

        self.statement = def.parameters.range();
        let parameters = &def.parameters;
        let every = parameters
            .posonlyargs
            .iter()
            .chain(&parameters.args)
            .chain(&parameters.kwonlyargs);
        for parameter in every.clone() {
            if let Some(default) = &parameter.default {
                self.expression(default, out);
            }
        }

        let index = self.funcs.len() as u32;
        let name = def.name.id.as_str();

        let qualname = match self.class {
            Some(class) => format!("{}.{name}", self.classes[class as usize].name),
            None => name.to_string(),
        };

        let mut function = func(
            name,
            &qualname,
            def.name.range(),
            self.class,
            Some(self.current),
        );
        function.kind = kind;
        function.returns = def.returns.as_deref().map(annotation);

        if let Some(Stmt::Expr(first)) = def.body.first()
            && let ast::Expr::StringLiteral(string) = first.value.as_ref()
        {
            function.declared = docstring::declared(string.value.to_str());
        }

        for (position, parameter) in every.enumerate() {
            let parameter = &parameter.parameter;

            let bind = match (&parameter.annotation, self.class, position, kind) {
                (_, Some(class), 0, FnKind::Plain | FnKind::Property) => Bind::SelfOf(class),
                (_, Some(class), 0, FnKind::ClassMethod) => Bind::ClsOf(class),
                (Some(annotated), ..) => Bind::Annot(annotation(annotated)),
                _ => Bind::Opaque,
            };

            function
                .locals
                .insert(parameter.name.id.to_string(), vec![bind]);
        }
        for parameter in parameters.vararg.iter().chain(&parameters.kwarg) {
            function
                .locals
                .insert(parameter.name.id.to_string(), vec![Bind::Opaque]);
        }

        self.funcs.push(function);
        match self.class {
            Some(class) => {
                // a property's setter shares its name, and the getter is the one that's read
                let methods = &mut self.classes[class as usize].methods;
                if !(kind == FnKind::Property && methods.contains_key(name)) {
                    methods.insert(name.into(), index);
                }
            }
            None => self.bind(name, Bind::Func(index)),
        }

        // the body is its own scope, with no class, no handlers and no checks around it:
        // it runs later, when what was checked may not hold
        let outer = (
            self.current,
            self.class.take(),
            std::mem::take(&mut self.caught),
            std::mem::take(&mut self.facts),
        );
        self.current = index;

        let mut body = Vec::new();
        self.statements(&def.body, &mut body);
        self.funcs[index as usize].body = body;

        (self.current, self.class, self.caught, self.facts) = outer;
    }

    fn class(&mut self, def: &ast::StmtClassDef, out: &mut Vec<Node>) {
        self.statement = def.name.range();
        for decorator in &def.decorator_list {
            self.expression(&decorator.expression, out);
        }

        let mut bases = Vec::new();
        if let Some(arguments) = &def.arguments {
            for base in &arguments.args {
                self.expression(base, out);
                bases.push(lower(base));
            }
        }

        let index = self.classes.len() as u32;
        self.classes.push(Class {
            name: def.name.id.to_string(),
            bases,
            methods: HashMap::new(),
            attrs: HashMap::new(),
            scope: self.current,
        });
        self.bind(&def.name.id, Bind::Class(index));

        // statements in a class body run when the class is defined, in the enclosing function
        let outer = (self.class.replace(index), std::mem::take(&mut self.facts));
        self.statements(&def.body, out);
        (self.class, self.facts) = outer;
    }

    fn with(&mut self, stmt: &ast::StmtWith, out: &mut Vec<Node>) {
        let mut suppressed = None;

        for item in &stmt.items {
            self.statement = item.context_expr.range();
            self.expression(&item.context_expr, out);
            let manager = lower(&item.context_expr);

            if let ast::Expr::Call(call) = &item.context_expr
                && lower(&call.func).last() == Some("suppress")
            {
                suppressed = Some(call.arguments.args.iter().map(lower).collect());
            } else if manager != Expr::Unknown {
                for method in ["__enter__", "__exit__"] {
                    out.push(Node::Call {
                        callee: Expr::Attr(Box::new(manager.clone()), method.into()),
                        args: Args::default(),
                        at: item.context_expr.range(),
                        statement: item.context_expr.range(),
                        implicit: true,
                        callbacks: Vec::new(),
                    });
                }
            }

            match item.optional_vars.as_deref() {
                Some(ast::Expr::Name(name)) => self.bind(&name.id, Bind::Enter(manager)),
                Some(target) => self.bind_opaque(target),
                None => {}
            }
        }

        match suppressed {
            Some(classes) => {
                let mut body = Vec::new();
                self.statements(&stmt.body, &mut body);
                out.push(Node::Suppress { classes, body });
            }
            None => self.statements(&stmt.body, out),
        }
    }

    fn attempt(&mut self, stmt: &ast::StmtTry, out: &mut Vec<Node>) {
        let mut body = Vec::new();
        self.statements(&stmt.body, &mut body);

        let mut handlers = Vec::new();
        for ast::ExceptHandler::ExceptHandler(handler) in &stmt.handlers {
            let classes = handler.type_.as_deref().map(|classes| match classes {
                ast::Expr::Tuple(tuple) => tuple.elts.iter().map(lower).collect(),
                class => vec![lower(class)],
            });

            if let Some(name) = &handler.name {
                self.bind(&name.id, Bind::Opaque);
                self.caught.push(name.id.to_string());
            }

            let mut handled = Vec::new();
            self.statements(&handler.body, &mut handled);
            handlers.push(Handler {
                classes,
                body: handled,
            });

            if handler.name.is_some() {
                self.caught.pop();
            }
        }

        let (mut orelse, mut finally) = (Vec::new(), Vec::new());
        self.statements(&stmt.orelse, &mut orelse);
        self.statements(&stmt.finalbody, &mut finally);

        out.push(Node::Try {
            body,
            handlers,
            orelse,
            finally,
        });
    }

    fn raise(&mut self, stmt: &ast::StmtRaise, out: &mut Vec<Node>) {
        let statement = stmt.range();

        let what = match stmt.exc.as_deref() {
            None => Raised::Again,
            Some(ast::Expr::Name(name))
                if self.caught.iter().any(|caught| caught == name.id.as_str()) =>
            {
                let only = self.facts.iter().rev().find_map(|fact| match fact {
                    Fact::Is(value, classes) if value == name.id.as_str() => Some(classes),
                    _ => None,
                });
                match only {
                    Some(classes) => Raised::Only(classes.clone()),
                    None => Raised::Again,
                }
            }
            Some(raised) => {
                self.expression(raised, out);

                // raise X(...) raises an X, the same as raise X
                match lower(raised) {
                    Expr::Call(class) => Raised::Class(*class),
                    class => Raised::Class(class),
                }
            }
        };

        if let Some(cause) = &stmt.cause {
            self.expression(cause, out);
        }

        // underline the raise and what it raises, not a message that runs on for lines
        let at = stmt
            .exc
            .as_deref()
            .map_or(statement, |raised| match raised {
                ast::Expr::Call(call) => TextRange::new(statement.start(), call.func.end()),
                raised => TextRange::new(statement.start(), raised.end()),
            });

        out.push(Node::Raise {
            what,
            at,
            statement: self.statement,
        });
    }
}

/// the `lazy import` statements of a module. python allows them only at its top level
struct Lazy<'ast>(Vec<&'ast Stmt>);

impl<'ast> Visitor<'ast> for Lazy<'ast> {
    fn visit_stmt(&mut self, statement: &'ast Stmt) {
        match statement {
            Stmt::Import(ast::StmtImport { is_lazy: true, .. })
            | Stmt::ImportFrom(ast::StmtImportFrom { is_lazy: true, .. }) => self.0.push(statement),
            Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
            _ => visitor::walk_stmt(self, statement),
        }
    }

    fn visit_expr(&mut self, _: &'ast ast::Expr) {}
}

/// finds the calls and attribute reads in an expression
struct Expressions<'w, 'a> {
    walker: &'w mut Walker<'a>,
    out: &'w mut Vec<Node>,
}

impl<'ast> Visitor<'ast> for Expressions<'_, '_> {
    fn visit_expr(&mut self, expression: &'ast ast::Expr) {
        let statement = self.walker.statement;

        match expression {
            ast::Expr::Call(call) => {
                // the callee's own attribute isn't a read, but what it hangs off may be
                match call.func.as_ref() {
                    ast::Expr::Attribute(attribute) => self.visit_expr(&attribute.value),
                    callee => self.visit_expr(callee),
                }
                visitor::walk_arguments(self, &call.arguments);

                let values = call
                    .arguments
                    .args
                    .iter()
                    .chain(call.arguments.keywords.iter().map(|keyword| &keyword.value));
                let callbacks = values
                    .clone()
                    .map(lower)
                    .filter(|value| matches!(value, Expr::Name(_) | Expr::Attr(..)));

                let mut args = arguments(&call.arguments);
                args.checked = checked_call(call, &self.walker.facts);

                self.out.push(Node::Call {
                    callee: lower(&call.func),
                    args,
                    at: call.func.range(),
                    statement,
                    implicit: false,
                    callbacks: callbacks.collect(),
                });

                // app.add_exception_handler(SomeError, handler)
                if lower(&call.func).last() == Some("add_exception_handler")
                    && let Some(class) = call.arguments.args.first()
                {
                    self.walker.handled.push(lower(class));
                }
            }

            ast::Expr::Attribute(attribute) => {
                self.visit_expr(&attribute.value);

                if attribute.ctx.is_load() {
                    self.out.push(Node::Access {
                        expr: lower(expression),
                        at: attribute.attr.range(),
                        statement,
                    });
                }
            }

            // x[key] calls x.__getitem__, which only matters when we know what x is
            ast::Expr::Subscript(subscript) => {
                visitor::walk_expr(self, expression);

                let value = lower(&subscript.value);
                if subscript.ctx.is_load() && value != Expr::Unknown {
                    self.out.push(Node::Call {
                        callee: Expr::Attr(Box::new(value), "__getitem__".into()),
                        args: Args {
                            positional: 1,
                            checked: checked_subscript(subscript, &self.walker.facts),
                            ..Args::default()
                        },
                        at: subscript.range(),
                        statement,
                        implicit: true,
                        callbacks: Vec::new(),
                    });
                }
            }

            // `lazy import x` imports x where x is first read, so this may be where
            ast::Expr::Name(name) if name.ctx.is_load() => {
                if let Some(import) = self.walker.lazy_import(&name.id) {
                    self.out.push(Node::Import {
                        import: import.clone(),
                        at: name.range(),
                        statement,
                    });
                }
            }

            ast::Expr::Named(named) => {
                self.visit_expr(&named.value);
                self.walker
                    .assign(&named.target, Bind::Value(lower(&named.value)));
            }

            // `min(xs) if xs else 0`
            ast::Expr::If(ternary) => {
                self.visit_expr(&ternary.test);
                self.checked(&ternary.test, true, &ternary.body);
                self.checked(&ternary.test, false, &ternary.orelse);
            }

            // `xs and min(xs)`: each operand runs only when the ones before it allowed it
            ast::Expr::BoolOp(bool_op) => {
                let depth = self.walker.facts.len();
                let truth = bool_op.op == ast::BoolOp::And;

                for (index, value) in bool_op.values.iter().enumerate() {
                    self.visit_expr(value);

                    let rest = Touches::of_expressions(&bool_op.values[index + 1..]);
                    let mut facts = Vec::new();
                    facts_of(value, truth, &mut facts);
                    self.walker
                        .facts
                        .extend(facts.into_iter().filter(|fact| rest.keeps(fact)));
                }

                self.walker.facts.truncate(depth);
            }

            // a lambda or a generator runs later, when what was checked may not hold
            ast::Expr::Lambda(_) | ast::Expr::Generator(_) => {
                let outer = std::mem::take(&mut self.walker.facts);
                match expression {
                    ast::Expr::Generator(generator) => {
                        self.comprehension(&generator.generators, &[&generator.elt]);
                    }
                    _ => visitor::walk_expr(self, expression),
                }
                self.walker.facts = outer;
            }

            ast::Expr::ListComp(comprehension) => {
                self.comprehension(&comprehension.generators, &[&comprehension.elt]);
            }
            ast::Expr::SetComp(comprehension) => {
                self.comprehension(&comprehension.generators, &[&comprehension.elt]);
            }
            ast::Expr::DictComp(comprehension) => {
                let elements: Vec<&ast::Expr> = comprehension
                    .key
                    .as_deref()
                    .into_iter()
                    .chain([comprehension.value.as_ref()])
                    .collect();
                self.comprehension(&comprehension.generators, &elements);
            }

            _ => visitor::walk_expr(self, expression),
        }
    }

    fn visit_comprehension(&mut self, comprehension: &'ast ast::Comprehension) {
        self.walker.bind_opaque(&comprehension.target);
        visitor::walk_comprehension(self, comprehension);
    }
}

impl Expressions<'_, '_> {
    /// walk an expression with what a check made sure of, less what the expression undoes
    fn checked(&mut self, test: &ast::Expr, truth: bool, expression: &ast::Expr) {
        let depth = self.walker.facts.len();
        let touches = Touches::of_expressions(std::slice::from_ref(expression));

        let mut facts = Vec::new();
        facts_of(test, truth, &mut facts);
        self.walker
            .facts
            .extend(facts.into_iter().filter(|fact| touches.keeps(fact)));

        self.visit_expr(expression);
        self.walker.facts.truncate(depth);
    }

    /// `[p.relative_to(b) for p in ps if p.is_relative_to(b)]`: each `if` makes sure of
    /// something for what comes after it
    fn comprehension(&mut self, generators: &[ast::Comprehension], elements: &[&ast::Expr]) {
        let depth = self.walker.facts.len();

        for (index, generator) in generators.iter().enumerate() {
            self.visit_expr(&generator.iter);
            self.walker.bind_each(&generator.target, &generator.iter);
            self.visit_expr(&generator.target);

            if let Some(fact) = listed(&generator.target, &generator.iter) {
                let mut rest = Touches::of_expressions(&generator.ifs);
                for later in &generators[index + 1..] {
                    rest.walk_comprehension(later);
                }
                for element in elements {
                    rest.visit_expr(element);
                }
                self.walker
                    .facts
                    .extend(Some(fact).filter(|fact| rest.keeps(fact)));
            }

            for (at, condition) in generator.ifs.iter().enumerate() {
                self.visit_expr(condition);

                // what runs after this check, for as long as the check holds: the later
                // checks, the later loops, and the elements
                let mut rest = Touches::of_expressions(&generator.ifs[at + 1..]);
                for later in &generators[index + 1..] {
                    rest.walk_comprehension(later);
                }
                for element in elements {
                    rest.visit_expr(element);
                }

                let mut facts = Vec::new();
                facts_of(condition, true, &mut facts);
                self.walker
                    .facts
                    .extend(facts.into_iter().filter(|fact| rest.keeps(fact)));
            }
        }

        for element in elements {
            self.visit_expr(element);
        }
        self.walker.facts.truncate(depth);
    }
}

/// something a check made sure of, about values written as `text` gives them
#[derive(Clone, Debug, PartialEq)]
enum Fact {
    /// `a.is_relative_to(b)`, so `a.relative_to(b)` can't raise ValueError
    Relative(String, String),
    /// `key in d`, so `d[key]` can't raise KeyError
    Contains(String, String),
    /// `xs` or `len(xs)` was true, so `min(xs)` and `max(xs)` aren't of nothing
    Filled(String),
    /// `isinstance(e, X)`, so `raise e` raises an X
    Is(String, Vec<Expr>),
}

/// what a value is, as text, if it's the same value every time it's written: a name, an
/// attribute of one, a `.joinpath()` of those, or a string or whole number
fn text(expression: &ast::Expr) -> Option<String> {
    match expression {
        ast::Expr::Name(name) => Some(name.id.to_string()),
        ast::Expr::Attribute(attribute) => {
            Some(format!("{}.{}", text(&attribute.value)?, attribute.attr.id))
        }
        ast::Expr::Call(call)
            if call.arguments.keywords.is_empty()
                && matches!(call.func.as_ref(), ast::Expr::Attribute(attribute) if attribute.attr.id.as_str() == "joinpath") =>
        {
            let ast::Expr::Attribute(attribute) = call.func.as_ref() else {
                return None;
            };
            let parts: Option<Vec<String>> = call.arguments.args.iter().map(text).collect();
            Some(format!(
                "{}.joinpath({})",
                text(&attribute.value)?,
                parts?.join(", ")
            ))
        }
        ast::Expr::StringLiteral(string) => Some(format!("{:?}", string.value.to_str())),
        ast::Expr::NumberLiteral(number) => match &number.value {
            Number::Int(int) => Some(int.to_string()),
            _ => None,
        },
        _ => None,
    }
}

/// what a test makes sure of when it comes out as `truth`
fn facts_of(test: &ast::Expr, truth: bool, facts: &mut Vec<Fact>) {
    match test {
        // `a and b` being true, or `a or b` being false, says the same of every operand
        ast::Expr::BoolOp(bool_op) if (bool_op.op == ast::BoolOp::And) == truth => {
            for value in &bool_op.values {
                facts_of(value, truth, facts);
            }
        }

        ast::Expr::UnaryOp(unary) if unary.op == ast::UnaryOp::Not => {
            facts_of(&unary.operand, !truth, facts)
        }

        ast::Expr::Call(call) if truth && call.arguments.keywords.is_empty() => {
            match (call.func.as_ref(), &call.arguments.args[..]) {
                (ast::Expr::Attribute(attribute), [other])
                    if attribute.attr.id.as_str() == "is_relative_to" =>
                {
                    if let (Some(path), Some(other)) = (text(&attribute.value), text(other)) {
                        facts.push(Fact::Relative(path, other));
                    }
                }
                (ast::Expr::Name(name), [value]) if name.id.as_str() == "len" => {
                    facts.extend(text(value).map(Fact::Filled));
                }
                (ast::Expr::Name(name), [value, classes])
                    if name.id.as_str() == "isinstance"
                        && let ast::Expr::Name(value) = value =>
                {
                    let classes = match classes {
                        ast::Expr::Tuple(tuple) => tuple.elts.iter().map(lower).collect(),
                        class => vec![lower(class)],
                    };
                    facts.push(Fact::Is(value.id.to_string(), classes));
                }
                _ => {}
            }
        }

        ast::Expr::Compare(compare) if compare.ops.len() == 1 => {
            let [left, right] = &compare.operands[..] else {
                return;
            };
            let length = |side: &ast::Expr| match side {
                ast::Expr::Call(call)
                    if matches!(call.func.as_ref(), ast::Expr::Name(name) if name.id.as_str() == "len")
                        && call.arguments.keywords.is_empty()
                        && call.arguments.args.len() == 1 =>
                {
                    text(&call.arguments.args[0])
                }
                _ => None,
            };
            let number = |side: &ast::Expr| match side {
                ast::Expr::NumberLiteral(number) => match &number.value {
                    Number::Int(int) => int.as_u64(),
                    _ => None,
                },
                _ => None,
            };

            match (compare.ops[0], truth) {
                (ast::CmpOp::In, true) | (ast::CmpOp::NotIn, false) => {
                    if let (Some(key), Some(container)) = (text(left), text(right)) {
                        facts.push(Fact::Contains(key, container));
                    }
                }

                // len(xs) > 0, len(xs) >= 1, len(xs) != 0, and len(xs) == 0 being false
                (ast::CmpOp::Gt, true) | (ast::CmpOp::NotEq, true) | (ast::CmpOp::Eq, false)
                    if number(right) == Some(0) =>
                {
                    facts.extend(length(left).map(Fact::Filled));
                }
                (ast::CmpOp::GtE, true) if number(right) == Some(1) => {
                    facts.extend(length(left).map(Fact::Filled));
                }
                _ => {}
            }
        }

        ast::Expr::Name(_) | ast::Expr::Attribute(_) if truth => {
            facts.extend(text(test).map(Fact::Filled));
        }

        _ => {}
    }
}

/// what looping over a directory's listing makes sure of: that each path is under it.
/// `base.glob()`, `base.rglob()` and `base.iterdir()` join what they find onto base
fn listed(target: &ast::Expr, iter: &ast::Expr) -> Option<Fact> {
    let ast::Expr::Name(name) = target else {
        return None;
    };

    let iter = match iter {
        ast::Expr::Call(call)
            if matches!(call.func.as_ref(), ast::Expr::Name(name) if name.id.as_str() == "sorted")
                && call.arguments.args.len() == 1 =>
        {
            &call.arguments.args[0]
        }
        iter => iter,
    };

    match iter {
        ast::Expr::Call(call) => match call.func.as_ref() {
            ast::Expr::Attribute(attribute)
                if matches!(attribute.attr.id.as_str(), "glob" | "rglob" | "iterdir") =>
            {
                Some(Fact::Relative(name.id.to_string(), text(&attribute.value)?))
            }
            _ => None,
        },
        _ => None,
    }
}

/// the classes the checks around a call rule out
fn checked_call(call: &ast::ExprCall, facts: &[Fact]) -> Vec<String> {
    if facts.is_empty() || !call.arguments.keywords.is_empty() {
        return Vec::new();
    }

    let fact = match (call.func.as_ref(), &call.arguments.args[..]) {
        (ast::Expr::Attribute(attribute), [other])
            if attribute.attr.id.as_str() == "relative_to" =>
        {
            match (text(&attribute.value), text(other)) {
                (Some(path), Some(other)) => Fact::Relative(path, other),
                _ => return Vec::new(),
            }
        }
        (ast::Expr::Name(name), [values]) if matches!(name.id.as_str(), "min" | "max") => {
            match text(values) {
                Some(values) => Fact::Filled(values),
                None => return Vec::new(),
            }
        }
        _ => return Vec::new(),
    };

    match facts.contains(&fact) {
        true => vec!["ValueError".into()],
        false => Vec::new(),
    }
}

/// the classes the checks around `d[key]` rule out
fn checked_subscript(subscript: &ast::ExprSubscript, facts: &[Fact]) -> Vec<String> {
    match (text(&subscript.slice), text(&subscript.value)) {
        (Some(key), Some(container)) => match facts.contains(&Fact::Contains(key, container)) {
            true => vec!["KeyError".into()],
            false => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// builtins that leave what they're handed as it was
const LEAVES: &[&str] = &[
    "len",
    "min",
    "max",
    "sorted",
    "sum",
    "any",
    "all",
    "list",
    "tuple",
    "set",
    "frozenset",
    "dict",
    "str",
    "repr",
    "int",
    "float",
    "bool",
    "isinstance",
    "hasattr",
    "getattr",
    "print",
    "enumerate",
    "zip",
    "reversed",
    "abs",
    "round",
    "format",
    "id",
    "hash",
    "type",
];

/// methods that take something out of what they're called on
const EMPTIES: &[&str] = &[
    "pop",
    "popitem",
    "popleft",
    "clear",
    "remove",
    "discard",
    "__delitem__",
];

/// what a stretch of code may undo of a check before it: names bound again, things taken
/// out of containers, and objects handed to code that may change them
#[derive(Default)]
struct Touches {
    /// names and attributes assigned, deleted, or bound by a loop, import or def
    bound: Vec<String>,
    /// containers something was taken out of
    emptied: Vec<String>,
    /// objects whose methods were called
    called: Vec<String>,
    /// objects handed to a call that may change them
    handed: Vec<String>,
}

impl Touches {
    fn of_statements(body: &[Stmt]) -> Touches {
        let mut touches = Touches::default();
        touches.visit_body(body);
        touches
    }

    fn of_expressions(expressions: &[ast::Expr]) -> Touches {
        let mut touches = Touches::default();
        for expression in expressions {
            touches.visit_expr(expression);
        }
        touches
    }

    /// the clauses of an `if` from this one on
    fn of_clauses(clause: &ast::ElifElseClause, clauses: &[ast::ElifElseClause]) -> Touches {
        let mut touches = Touches::default();
        let from = clauses
            .iter()
            .position(|other| std::ptr::eq(other, clause))
            .unwrap_or(0);

        for clause in &clauses[from..] {
            if let Some(test) = &clause.test {
                touches.visit_expr(test);
            }
            touches.visit_body(&clause.body);
        }
        touches
    }

    fn walk_comprehension(&mut self, comprehension: &ast::Comprehension) {
        visitor::walk_comprehension(self, comprehension);
    }

    /// whether a fact still holds after this code
    fn keeps(&self, fact: &Fact) -> bool {
        // `b` is `a`, or something `a` hangs off of
        let covers = |b: &str, a: &str| {
            a == b || a.starts_with(&format!("{b}.")) || a.starts_with(&format!("{b}("))
        };
        let bound = |a: &str| self.bound.iter().any(|b| covers(b, a));

        match fact {
            Fact::Relative(path, other) => !bound(path) && !bound(other),
            Fact::Is(value, _) => !bound(value),
            Fact::Contains(_, container) | Fact::Filled(container) => {
                let key = match fact {
                    Fact::Contains(key, _) => Some(key.as_str()),
                    _ => None,
                };

                !bound(container)
                    && !key.is_some_and(bound)
                    && !self.emptied.iter().any(|b| covers(b, container))
                    && !self.handed.iter().any(|b| covers(b, container))
                    // a method of what the container hangs off of may change it
                    && !self
                        .called
                        .iter()
                        .any(|b| b != container && covers(b, container))
            }
        }
    }
}

impl<'ast> Visitor<'ast> for Touches {
    fn visit_stmt(&mut self, statement: &'ast Stmt) {
        match statement {
            Stmt::FunctionDef(def) => self.bound.push(def.name.id.to_string()),
            Stmt::ClassDef(def) => self.bound.push(def.name.id.to_string()),
            Stmt::Import(import) => self.bound.extend(import.names.iter().map(|alias| {
                let name = alias.asname.as_ref().unwrap_or(&alias.name).id.as_str();
                name.split('.').next().unwrap_or(name).to_string()
            })),
            Stmt::ImportFrom(import) => self.bound.extend(
                import
                    .names
                    .iter()
                    .map(|alias| alias.asname.as_ref().unwrap_or(&alias.name).id.to_string()),
            ),
            Stmt::Global(global) => self
                .bound
                .extend(global.names.iter().map(|name| name.id.to_string())),
            Stmt::Nonlocal(nonlocal) => self
                .bound
                .extend(nonlocal.names.iter().map(|name| name.id.to_string())),
            _ => {}
        }
        visitor::walk_stmt(self, statement);
    }

    fn visit_expr(&mut self, expression: &'ast ast::Expr) {
        match expression {
            ast::Expr::Name(name) if !name.ctx.is_load() => self.bound.push(name.id.to_string()),
            ast::Expr::Attribute(attribute) if !attribute.ctx.is_load() => {
                self.bound
                    .extend(text(expression).or_else(|| text(&attribute.value)));
            }
            // `d[key] = value`, `del d[key]`, `xs[:] = []`
            ast::Expr::Subscript(subscript) if !subscript.ctx.is_load() => {
                self.emptied.extend(text(&subscript.value));
            }
            ast::Expr::Call(call) => {
                if let ast::Expr::Attribute(attribute) = call.func.as_ref()
                    && let Some(owner) = text(&attribute.value)
                {
                    match EMPTIES.contains(&attribute.attr.id.as_str()) {
                        true => self.emptied.push(owner),
                        false => self.called.push(owner),
                    }
                }

                let leaves = matches!(call.func.as_ref(), ast::Expr::Name(name) if LEAVES.contains(&name.id.as_str()));
                if !leaves {
                    let values = call
                        .arguments
                        .args
                        .iter()
                        .chain(call.arguments.keywords.iter().map(|keyword| &keyword.value));
                    self.handed.extend(values.filter_map(text));
                }
            }
            _ => {}
        }
        visitor::walk_expr(self, expression);
    }

    fn visit_except_handler(&mut self, handler: &'ast ast::ExceptHandler) {
        let ast::ExceptHandler::ExceptHandler(handler) = handler;
        self.bound
            .extend(handler.name.as_ref().map(|name| name.id.to_string()));
        if let Some(class) = &handler.type_ {
            self.visit_expr(class);
        }
        self.visit_body(&handler.body);
    }

    fn visit_pattern(&mut self, pattern: &'ast ast::Pattern) {
        let name = match pattern {
            ast::Pattern::MatchAs(pattern) => pattern.name.as_ref(),
            ast::Pattern::MatchStar(pattern) => pattern.name.as_ref(),
            ast::Pattern::MatchMapping(pattern) => pattern.rest.as_ref(),
            _ => None,
        };
        self.bound.extend(name.map(|name| name.id.to_string()));
        visitor::walk_pattern(self, pattern);
    }
}

/// an expression as name resolution sees it
fn lower(expression: &ast::Expr) -> Expr {
    match expression {
        ast::Expr::Name(name) => Expr::Name(name.id.to_string()),
        ast::Expr::Attribute(attribute) => Expr::Attr(
            Box::new(lower(&attribute.value)),
            attribute.attr.id.to_string(),
        ),
        ast::Expr::Call(call) => Expr::Call(Box::new(lower(&call.func))),
        ast::Expr::Await(awaited) => lower(&awaited.value),
        ast::Expr::Named(named) => lower(&named.value),
        ast::Expr::Tuple(tuple) => Expr::Tuple(tuple.elts.iter().map(lower).collect()),
        _ => Expr::Unknown,
    }
}

/// the class an annotation says a value is an instance of
fn annotation(expression: &ast::Expr) -> Expr {
    match expression {
        ast::Expr::Name(_) | ast::Expr::Attribute(_) => lower(expression),

        // "Forward", "module.Forward" and "Forward | None"
        ast::Expr::StringLiteral(string) => {
            let text = string.value.to_str();
            let text = text
                .split('|')
                .map(str::trim)
                .find(|part| *part != "None")
                .unwrap_or("");

            let identifier = |name: &str| {
                !name.is_empty()
                    && name
                        .chars()
                        .all(|character| character.is_alphanumeric() || character == '_')
            };
            if !text.split('.').all(identifier) {
                return Expr::Unknown;
            }

            let mut names = text.split('.');
            let first = names.next().unwrap_or("");
            names.fold(Expr::Name(first.into()), |base, name| {
                Expr::Attr(Box::new(base), name.into())
            })
        }

        // X | None
        ast::Expr::BinOp(binary) if binary.op == Operator::BitOr => {
            match (annotation(&binary.left), annotation(&binary.right)) {
                (Expr::Unknown, right) => right,
                (left, _) => left,
            }
        }

        // Optional[X], Annotated[X, ...], Final[X], ClassVar[X]
        ast::Expr::Subscript(subscript) => match lower(&subscript.value).last() {
            Some("Optional" | "Final" | "ClassVar" | "Required" | "NotRequired") => {
                annotation(&subscript.slice)
            }

            // list[X], Iterator[X], Generator[X, None, None], tuple[X, ...]: what going over
            // one gives. a mapping gives its keys, which is rarely what's wanted, so it's left
            Some(
                "list" | "List" | "set" | "Set" | "frozenset" | "FrozenSet" | "deque" | "Deque"
                | "Sequence" | "MutableSequence" | "AbstractSet" | "MutableSet" | "Collection"
                | "Iterable" | "Iterator" | "Generator" | "Reversible" | "AsyncIterable"
                | "AsyncIterator" | "AsyncGenerator",
            ) => {
                let each = match subscript.slice.as_ref() {
                    ast::Expr::Tuple(tuple) => tuple.elts.first(),
                    each => Some(each),
                };
                match each.map(annotation) {
                    Some(Expr::Unknown) | None => Expr::Unknown,
                    Some(each) => Expr::Many(Box::new(each)),
                }
            }
            Some("tuple" | "Tuple") => match subscript.slice.as_ref() {
                ast::Expr::Tuple(tuple)
                    if tuple.elts.len() == 2 && tuple.elts[1].is_ellipsis_literal_expr() =>
                {
                    match annotation(&tuple.elts[0]) {
                        Expr::Unknown => Expr::Unknown,
                        each => Expr::Many(Box::new(each)),
                    }
                }
                _ => Expr::Unknown,
            },
            Some("Annotated") => match subscript.slice.as_ref() {
                ast::Expr::Tuple(tuple) => tuple.elts.first().map_or(Expr::Unknown, annotation),
                _ => Expr::Unknown,
            },
            _ => Expr::Unknown,
        },

        _ => Expr::Unknown,
    }
}

fn arguments(arguments: &ast::Arguments) -> Args {
    let positional = arguments
        .args
        .iter()
        .filter(|argument| !argument.is_starred_expr())
        .count();
    let keywords = arguments.keywords.iter().filter_map(|keyword| {
        let truth = match &keyword.value {
            ast::Expr::BooleanLiteral(boolean) if boolean.value => Truth::True,
            ast::Expr::BooleanLiteral(_) | ast::Expr::NoneLiteral(_) => Truth::False,
            ast::Expr::NumberLiteral(number) => match &number.value {
                Number::Int(int) if int.as_u8() == Some(0) => Truth::False,
                _ => Truth::True,
            },
            ast::Expr::StringLiteral(string) if !string.value.is_empty() => Truth::True,
            _ => Truth::Unknown,
        };

        Some((keyword.arg.as_ref()?.id.to_string(), truth))
    });

    Args {
        positional: positional.min(255) as u8,
        keywords: keywords.collect(),
        literal: arguments.args.first().is_none_or(constant),
        numeric: arguments.args.first().is_some_and(numeric),
        outside: arguments.args.first().is_some_and(outside),
        first: arguments.args.first().map(lower),
        memory: false,
        python: None,
        checked: Vec::new(),
        constants: !(arguments.args.is_empty() && arguments.keywords.is_empty())
            && arguments.args.iter().all(constant)
            && arguments
                .keywords
                .iter()
                .all(|keyword| keyword.arg.is_some() && constant(&keyword.value)),
    }
}

/// a constant written out in the source
fn literal(expression: &ast::Expr) -> bool {
    match expression {
        ast::Expr::StringLiteral(_)
        | ast::Expr::BytesLiteral(_)
        | ast::Expr::NumberLiteral(_)
        | ast::Expr::BooleanLiteral(_)
        | ast::Expr::NoneLiteral(_)
        | ast::Expr::EllipsisLiteral(_) => true,
        ast::Expr::UnaryOp(unary) => literal(&unary.operand),
        ast::Expr::Tuple(tuple) => tuple.elts.iter().all(literal),
        ast::Expr::List(list) => list.elts.iter().all(literal),
        _ => false,
    }
}

/// a literal, or a name that says it's a constant: `PATTERN`, `re.VERBOSE`
fn constant(expression: &ast::Expr) -> bool {
    let shouts =
        |name: &str| name.chars().any(char::is_alphabetic) && !name.chars().any(char::is_lowercase);

    match expression {
        ast::Expr::Name(name) => shouts(&name.id),
        ast::Expr::Attribute(attribute) => shouts(&attribute.attr.id),
        expression => literal(expression),
    }
}

/// an expression that reads what the world handed the program: `input()`, `sys.argv[1]`, `os.environ["X"]`
fn outside(expression: &ast::Expr) -> bool {
    const OUTSIDE: &[&str] = &[
        "input",
        "argv",
        "environ",
        "getenv",
        "stdin",
        "readline",
        "readlines",
        "read_text",
    ];

    struct Names(bool);
    impl<'ast> Visitor<'ast> for Names {
        fn visit_expr(&mut self, expression: &'ast ast::Expr) {
            self.0 |= match expression {
                ast::Expr::Name(name) => OUTSIDE.contains(&name.id.as_str()),
                ast::Expr::Attribute(attribute) => OUTSIDE.contains(&attribute.attr.id.as_str()),
                _ => false,
            };
            visitor::walk_expr(self, expression);
        }
    }

    let mut names = Names(false);
    names.visit_expr(expression);
    names.0
}

/// an expression that's provably a number, so `int()` of it can't fail to parse
fn numeric(expression: &ast::Expr) -> bool {
    const NUMBERS: &[&str] = &[
        "len",
        "round",
        "abs",
        "int",
        "float",
        "sum",
        "ord",
        "floor",
        "ceil",
        "time",
        "monotonic",
        "perf_counter",
    ];

    match expression {
        ast::Expr::NumberLiteral(_) | ast::Expr::BooleanLiteral(_) => true,
        ast::Expr::UnaryOp(unary) => numeric(&unary.operand),
        ast::Expr::BinOp(binary) => match binary.op {
            Operator::Sub | Operator::Div | Operator::FloorDiv | Operator::Pow => true,
            _ => numeric(&binary.left) || numeric(&binary.right),
        },
        ast::Expr::Call(call) => lower(&call.func)
            .last()
            .is_some_and(|name| NUMBERS.contains(&name)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(source: &str) -> Module {
        extract(
            "package.module",
            Path::new("package/module.py"),
            source.into(),
            false,
            0,
        )
    }

    #[test]
    fn functions_classes_and_scopes() {
        let module = module(
            "import os.path\n\
             from . import sibling\n\
             from ..other import thing as renamed\n\
             class Store:\n\
             \x20   limit: int = 3\n\
             \x20   def __init__(self, path: Path):\n\
             \x20       self.path = path\n\
             \x20   @property\n\
             \x20   def size(self) -> int:\n\
             \x20       return 1\n\
             def load(store: 'Store | None'):\n\
             \x20   def inner(): pass\n",
        );

        let names: Vec<&str> = module
            .funcs
            .iter()
            .map(|function| function.qualname.as_str())
            .collect();
        assert_eq!(
            names,
            ["<module>", "Store.__init__", "Store.size", "load", "inner"]
        );

        let top = &module.funcs[0].locals;
        assert_eq!(
            top["os"],
            [Bind::Import(Import {
                module: "os".into(),
                name: None
            })]
        );
        assert_eq!(
            top["sibling"],
            [Bind::Import(Import {
                module: "package".into(),
                name: Some("sibling".into())
            })]
        );
        assert_eq!(
            top["renamed"],
            [Bind::Import(Import {
                module: "other".into(),
                name: Some("thing".into())
            })]
        );

        let store = &module.classes[0];
        assert_eq!(module.funcs[2].kind, FnKind::Property);
        assert!(store.attrs.contains_key("path") && store.attrs.contains_key("limit"));
        assert_eq!(
            module.funcs[3].locals["store"],
            [Bind::Annot(Expr::Name("Store".into()))]
        );
        assert_eq!(module.funcs[4].parent, Some(3));
    }

    #[test]
    fn ignore_comments() {
        let module = module(
            "x = 1  # ra: ignore[OSError, ValueError]\ny = 2  # RaiseAttention: IGNORE\n# ra: strict\n",
        );

        assert_eq!(module.ignores[&0].classes, ["OSError", "ValueError"]);
        assert!(module.ignores[&1].bare);
        assert_eq!(module.level, Some(Level::Strict));
    }
}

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
    Args, Bind, Check, Class, Expr, FnKind, Func, Handler, Ignore, Import, Module, Node, Raised,
    Slot, Truth,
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
        external,
        funcs: vec![func(
            "<module>",
            "<module>",
            TextRange::default(),
            None,
            None,
        )],
        classes: Vec::new(),
        handled: Vec::new(),
        withs: Vec::new(),
        current: 0,
        class: None,
        caught: Vec::new(),
        facts: Vec::new(),
        fleeting: Vec::new(),
        nesting: 0,
        statement: TextRange::default(),
        lazy: HashMap::new(),
        source: &source,
        bases: false,
        ends: Vec::new(),
    };

    if let ast::Mod::Module(tree) = parsed.syntax() {
        // a function may use a lazy import written further down, so they're found first
        let mut lazy = Lazy(Vec::new());
        lazy.visit_body(&tree.body);
        for statement in lazy.0 {
            walker.lazy_imports(statement);
        }
        walker.ends = tree
            .body
            .iter()
            .filter_map(|statement| match statement {
                Stmt::FunctionDef(def)
                    if def
                        .returns
                        .as_deref()
                        .map(lower)
                        .as_ref()
                        .and_then(Expr::last)
                        .is_some_and(|name| matches!(name, "NoReturn" | "Never")) =>
                {
                    Some(def.name.id.to_string())
                }
                _ => None,
            })
            .collect();

        let mut body = Vec::new();
        walker.statements(&tree.body, &mut body);
        walker.funcs[0].body = body;

        // a module's body is a root too, so its docstring may say what it lets out
        if let Some(Stmt::Expr(first)) = tree.body.first()
            && let ast::Expr::StringLiteral(string) = first.value.as_ref()
        {
            walker.funcs[0].declared = docstring::declared(string.value.to_str());
        }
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
        withs: Vec::new(),
        level: None,
        handled: walker.handled,
    };
    module.withs = walker
        .withs
        .iter()
        .map(|(header, whole)| {
            let first = module.line(header.start().to_u32());
            let last = module.line(header.end().to_u32().saturating_sub(1));
            (first..=last.max(first), *whole)
        })
        .collect();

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
        manages: false,
        returns: None,
        declared: Vec::new(),
        stated: false,
        check: None,
        params: Vec::new(),
        positional: 0,
        locals: HashMap::new(),
        body: Vec::new(),
    }
}

struct Walker<'a> {
    module: &'a str,
    is_package: bool,
    /// installed code, whose values aren't followed: it's big, and only ever a maybe
    external: bool,
    funcs: Vec<Func>,
    classes: Vec<Class>,
    handled: Vec<Expr>,
    /// every `with`: its header, and all of it
    withs: Vec<(TextRange, TextRange)>,
    /// the function whose body is being walked
    current: u32,
    /// the class whose body is being walked, if we're directly in one
    class: Option<u32>,
    /// the names enclosing handlers bound their exceptions to, innermost last, with None
    /// for a handler that bound none
    caught: Vec<Option<String>>,
    statement: TextRange,
    /// what the checks around the code being walked make sure of
    facts: Vec<Fact>,
    /// what a check made sure of that the block it guards undoes, which holds up to and in
    /// the statement that undoes it: `xs.pop()` in `if xs:`. only `demonic` goes by these
    fleeting: Vec<(u32, Fact)>,
    /// how many blocks deep the walk is, which is how long a fleeting fact lasts
    nesting: u32,
    /// names the module binds with `lazy import`, and what each imports when it's first used
    lazy: HashMap<String, Import>,
    source: &'a str,
    /// a class's bases are being walked, where a subscript gives the class its parameters
    bases: bool,
    /// the module's functions that never return, as `-> NoReturn` says
    ends: Vec<String>,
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
            // `for a, b in zip(xs, ys)`
            (ast::Expr::Tuple(tuple), ast::Expr::Call(call))
                if matches!(call.func.as_ref(), ast::Expr::Name(name) if name.id.as_str() == "zip")
                    && call.arguments.args.len() == tuple.elts.len()
                    && !call.arguments.args.iter().any(ast::Expr::is_starred_expr) =>
            {
                for (target, values) in tuple.elts.iter().zip(&call.arguments.args) {
                    match target {
                        ast::Expr::Name(name) => {
                            let each = Expr::Each(Box::new(lower(values)));
                            self.bind(&name.id, Bind::Unpacked(each));
                        }
                        target => self.bind_opaque(target),
                    }
                }
            }
            (ast::Expr::Tuple(tuple), values) => {
                self.unpack(&tuple.elts, Expr::Each(Box::new(lower(values))))
            }
            (target, _) => self.bind_opaque(target),
        }
    }

    /// bind each name a tuple is unpacked into to its member, for `demonic`
    fn unpack(&mut self, targets: &[ast::Expr], value: Expr) {
        let starred = targets.iter().position(ast::Expr::is_starred_expr);

        for (index, target) in targets.iter().enumerate() {
            match target {
                ast::Expr::Name(name) if starred.is_none_or(|starred| index < starred) => {
                    let member = Expr::Nth(Box::new(value.clone()), Some(index as i64));
                    self.bind(&name.id, Bind::Unpacked(member));
                }
                target => self.bind_opaque(target),
            }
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

            ast::Expr::Tuple(ast::ExprTuple { elts, .. })
            | ast::Expr::List(ast::ExprList { elts, .. }) => match bind {
                Bind::Value(value) => self.unpack(elts, value),
                _ => self.bind_opaque(target),
            },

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

    /// how a piece of the source reads in a message: on one line, and not too long
    fn shown(&self, range: TextRange) -> String {
        let text = self.source.get(range.to_std_range()).unwrap_or("…");
        let text: Vec<&str> = text.split_whitespace().collect();
        let text = text.join(" ");

        match text.char_indices().nth(40) {
            Some((end, _)) => format!("{}…", &text[..end]),
            None => text,
        }
    }

    /// something python does that may raise, for `demonic`. installed code's aren't noted,
    /// since it's never told of
    #[allow(clippy::too_many_arguments)]
    fn op(
        &self,
        out: &mut Vec<Node>,
        operand: Expr,
        methods: &[&str],
        raises: &[&str],
        checked: Vec<String>,
        what: String,
        at: TextRange,
    ) {
        if self.external {
            return;
        }

        out.push(Node::Op {
            operand,
            methods: methods.iter().map(|method| method.to_string()).collect(),
            raises: raises.iter().map(|class| class.to_string()).collect(),
            checked,
            unpacks: None,
            index: None,
            what,
            at,
            statement: self.statement,
        });
    }

    /// going over something: its class's `__iter__` and `__next__`, for `demonic`
    fn iterate(&self, out: &mut Vec<Node>, values: &ast::Expr) {
        let shown = self.shown(values.range());
        for method in ["__iter__", "__next__"] {
            let what = format!("{shown}.{method}()");
            self.op(
                out,
                lower(values),
                &[method],
                &[],
                Vec::new(),
                what,
                values.range(),
            );
        }
    }

    /// unpacking into names, which fails unless what's unpacked is as long as they need:
    /// `a, b = pair`. `value` is what's unpacked, or each of it in a loop, and `length` how
    /// long it's known to be from how it's written
    fn unpacking(
        &self,
        out: &mut Vec<Node>,
        targets: &ast::Expr,
        value: Expr,
        written: Option<&ast::Expr>,
        length: Option<usize>,
    ) {
        let (ast::Expr::Tuple(ast::ExprTuple { elts, .. })
        | ast::Expr::List(ast::ExprList { elts, .. })) = targets
        else {
            return;
        };

        let starred = elts.iter().any(ast::Expr::is_starred_expr);
        let needed = elts.len() - usize::from(starred);
        let facts = self.known();
        let named = written.and_then(text);
        let exactly = named
            .as_ref()
            .and_then(|name| exactly(name, &facts))
            .or(length);
        let least = named.as_ref().map_or(0, |name| at_least(name, &facts)) as usize;

        let fits = match starred {
            false => exactly == Some(needed),
            true => needed == 0 || least >= needed || length.is_some_and(|length| length >= needed),
        };
        let checked = match fits {
            true => vec!["ValueError".to_string()],
            false => Vec::new(),
        };

        let what = format!("unpacking into {}", self.shown(targets.range()));
        let mut node = Vec::new();
        self.op(
            &mut node,
            value,
            &[],
            &["ValueError"],
            checked,
            what,
            targets.range(),
        );
        if let Some(Node::Op { unpacks, .. }) = node.first_mut() {
            *unpacks = (!starred).then_some(needed);
        }
        out.extend(node);
    }

    fn statements(&mut self, body: &[Stmt], out: &mut Vec<Node>) {
        let depth = self.facts.len();
        self.nesting += 1;

        for (index, statement) in body.iter().enumerate() {
            // what the statement before undid no longer holds
            if index > 0 && !self.fleeting.is_empty() {
                let before = Touches::of_statements(&body[index - 1..index]);
                self.fleeting.retain(|(_, fact)| before.keeps(fact));
            }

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
                let facts = self.made_sure(&stmt.test, false);
                self.hold(facts, &rest, self.nesting);
            } else if let Stmt::If(stmt) = statement
                && stmt.elif_else_clauses.is_empty()
                && let Some(Stmt::Expr(last)) = stmt.body.last()
                && let ast::Expr::Call(call) = last.value.as_ref()
                && self.ends(&call.func)
            {
                // `if not args: _die()`, with `def _die() -> NoReturn`. only `demonic` goes by
                // it, so it's held as a fleeting fact is, up to whatever undoes it
                let facts = self.made_sure(&stmt.test, false);
                let nesting = self.nesting;
                self.fleeting
                    .extend(facts.into_iter().map(|fact| (nesting, fact)));
            }

            // `paths = sorted(base.glob("*"))`: what the value is, for the rest of the block
            let assigned = match statement {
                Stmt::Assign(assign) if assign.targets.len() == 1 => {
                    Some((&assign.targets[0], assign.value.as_ref()))
                }
                Stmt::AnnAssign(assign) => assign
                    .value
                    .as_deref()
                    .map(|value| (assign.target.as_ref(), value)),
                _ => None,
            };
            if let Some((ast::Expr::Name(name), value)) = assigned
                && !self.external
            {
                let facts = assigned_facts(&name.id, value, &self.facts);
                // most values say nothing, so the rest is only read for the ones that do
                if !facts.is_empty() {
                    let rest = Touches::of_statements(&body[index + 1..]);
                    self.facts
                        .extend(facts.into_iter().filter(|fact| rest.keeps(fact)));
                }
            }
        }

        self.facts.truncate(depth);
        let nesting = self.nesting;
        self.fleeting.retain(|(level, _)| *level < nesting);
        self.nesting -= 1;
    }

    /// add what a check made sure of: what the code it guards keeps for good, and what it
    /// undoes for `demonic`, up to the statement that undoes it
    fn hold(&mut self, facts: Vec<Fact>, code: &Touches, nesting: u32) {
        for fact in facts {
            match code.keeps(&fact) {
                true => self.facts.push(fact),
                false => self.fleeting.push((nesting, fact)),
            }
        }
    }

    /// whether calling this never returns: `sys.exit()`, or a function of the module's
    /// annotated `-> NoReturn`
    fn ends(&self, callee: &ast::Expr) -> bool {
        match callee {
            ast::Expr::Name(name) => {
                matches!(name.id.as_str(), "exit" | "quit")
                    || self.ends.contains(&name.id.to_string())
            }
            ast::Expr::Attribute(attribute) => matches!(
                (lower(&attribute.value).last(), attribute.attr.id.as_str()),
                (Some("sys"), "exit") | (Some("os"), "_exit" | "abort")
            ),
            _ => false,
        }
    }

    /// what's known where code is walked, fleeting facts too, for `demonic`'s checks
    fn known(&self) -> Vec<Fact> {
        let fleeting = self.fleeting.iter().map(|(_, fact)| fact.clone());
        self.facts.iter().cloned().chain(fleeting).collect()
    }

    /// what a test coming out as `truth` makes sure of, and what that says of what's known.
    /// `xs` being filled says the list it was taken from is filled too
    fn made_sure(&self, test: &ast::Expr, truth: bool) -> Vec<Fact> {
        let mut facts = Vec::new();
        facts_of(test, truth, &mut facts);

        let mut implied = Vec::new();
        for fact in &facts {
            if let Fact::Filled(part) = fact {
                implied.extend(self.facts.iter().filter_map(|known| match known {
                    Fact::Within(within, whole) if within == part => {
                        Some(Fact::Filled(whole.clone()))
                    }
                    _ => None,
                }));
            }
        }

        facts.extend(implied);
        facts
    }

    /// walk a block with what a check made sure of, less what the block undoes
    fn guarded(&mut self, test: &ast::Expr, truth: bool, body: &[Stmt], out: &mut Vec<Node>) {
        let depth = self.facts.len();
        let touches = Touches::of_statements(body);

        let facts = self.made_sure(test, truth);
        self.hold(facts, &touches, self.nesting + 1);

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
                    let length = written_length(&assign.value);
                    self.unpacking(
                        out,
                        target,
                        lower(&assign.value),
                        Some(&assign.value),
                        length,
                    );
                    self.assign(target, Bind::Value(lower(&assign.value)));
                }
            }

            Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    self.expression(value, out);
                }

                // `Pool: TypeAlias = Connection[DictRow]` names a class, like `type` does
                match (&assign.value, lower(&assign.annotation).last()) {
                    (Some(value), Some("TypeAlias")) => {
                        self.assign(&assign.target, Bind::Value(annotation(value)))
                    }
                    _ => self.assign(&assign.target, Bind::Annot(annotation(&assign.annotation))),
                }

                // `self._connect: Callable[[], Conn] = connect` keeps what it's given. the
                // annotation is still what the attribute is taken to be
                if let (ast::Expr::Attribute(_), Some(value)) =
                    (assign.target.as_ref(), assign.value.as_deref())
                {
                    self.assign(&assign.target, Bind::Value(lower(value)));
                }

                // `ERRORS: tuple[type[Exception], ...] = (A, B)` is still a tuple of classes
                if let Some(ast::Expr::Tuple(_)) = assign.value.as_deref() {
                    self.assign(
                        &assign.target,
                        Bind::Value(lower(assign.value.as_deref().unwrap())),
                    );
                }
            }

            // `type Pool = Connection[DictRow]`
            Stmt::TypeAlias(alias) => {
                self.assign(&alias.name, Bind::Value(annotation(&alias.value)))
            }

            Stmt::AugAssign(assign) => {
                self.expression(&assign.target, out);
                self.expression(&assign.value, out);

                // `counts[key] += 1` reads it before it writes it
                if let ast::Expr::Subscript(subscript) = assign.target.as_ref() {
                    self.item(out, subscript, "__getitem__");
                    self.item(out, subscript, "__setitem__");
                }
                self.arithmetic(
                    out,
                    &assign.target,
                    assign.op,
                    &assign.value,
                    assign.range(),
                );
            }

            Stmt::For(stmt) => {
                self.statement = stmt.iter.range();
                self.expression(&stmt.iter, out);
                self.iterate(out, &stmt.iter);
                let each = Expr::Each(Box::new(lower(&stmt.iter)));
                self.unpacking(out, &stmt.target, each, None, each_length(&stmt.iter));
                self.bind_each(&stmt.target, &stmt.iter);

                // `for path in base.glob("*")`: each path is under base. what's known of what's
                // gone over has to last the whole loop, since the body may add to it
                let depth = self.facts.len();
                let body = Touches::of_statements(&stmt.body);
                let lasting: Vec<Fact> = self
                    .facts
                    .iter()
                    .filter(|fact| body.keeps(fact))
                    .cloned()
                    .collect();
                self.facts.extend(
                    each_of(&stmt.target, &stmt.iter, &lasting)
                        .into_iter()
                        .filter(|fact| body.keeps(fact)),
                );
                // the body goes round again, after whatever undid them
                self.fleeting.retain(|(_, fact)| body.keeps(fact));
                self.statements(&stmt.body, out);
                self.facts.truncate(depth);

                self.statements(&stmt.orelse, out);
            }

            Stmt::While(stmt) => {
                self.statement = stmt.test.range();
                self.expression(&stmt.test, out);
                let body = Touches::of_statements(&stmt.body);
                self.fleeting.retain(|(_, fact)| body.keeps(fact));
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
                    let facts = self.made_sure(before, false);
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

            Stmt::Expr(stmt) => {
                self.expression(&stmt.value, out);
                if stmt.value.is_yield_expr() {
                    out.push(Node::Yield);
                }
            }
            Stmt::Assert(stmt) => {
                self.expression(&stmt.test, out);
                let at = TextRange::new(stmt.range().start(), stmt.test.end());
                self.op(
                    out,
                    Expr::Unknown,
                    &[],
                    &["AssertionError"],
                    Vec::new(),
                    "assert".into(),
                    at,
                );
            }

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
                self.item(out, subscript, "__setitem__");
            }
            ast::Expr::Attribute(attribute) => self.expression(&attribute.value, out),
            ast::Expr::Tuple(tuple) => tuple
                .elts
                .iter()
                .for_each(|element| self.expression_targets(element, out)),
            _ => {}
        }
    }

    /// `xs[i]` read, written or deleted, for `demonic`: an IndexError or a KeyError, unless
    /// the checks around it rule them out, or its class has its own method for it
    fn item(&self, out: &mut Vec<Node>, subscript: &ast::ExprSubscript, method: &str) {
        // `Generic[T]` and `dict[str, int]` give a class its parameters, which can't fail
        let class = match subscript.value.as_ref() {
            ast::Expr::Name(name) => Some(name.id.as_str()),
            ast::Expr::Attribute(attribute) => Some(attribute.attr.id.as_str()),
            _ => None,
        };
        let typing = class.is_some_and(|class| {
            FORMS.contains(&class)
                || matches!(
                    class,
                    "dict" | "list" | "tuple" | "set" | "frozenset" | "type"
                )
        });
        if self.bases || typing {
            return;
        }

        let raises: &[&str] = match method {
            "__setitem__" => &["IndexError"],
            _ => &["IndexError", "KeyError"],
        };
        let shown = self.shown(subscript.value.range());
        let what = match method {
            "__delitem__" => format!("del {shown}[…]"),
            "__setitem__" => format!("{shown}[…] ="),
            _ => format!("{shown}[…]"),
        };
        let checked = checked_item(subscript, &self.known());
        let operand = lower(&subscript.value);
        let mut node = Vec::new();
        self.op(
            &mut node,
            operand,
            &[method],
            raises,
            checked,
            what,
            subscript.range(),
        );
        if let Some(Node::Op { index: at, .. }) = node.first_mut() {
            *at = index(&subscript.slice);
        }
        out.extend(node);
    }

    /// `a / b` and the rest, for `demonic`: dividing by 0, unless the divisor can't be, and
    /// whatever the left side's class does for the operator, if it's the project's
    fn arithmetic(
        &self,
        out: &mut Vec<Node>,
        left: &ast::Expr,
        operator: Operator,
        right: &ast::Expr,
        at: TextRange,
    ) {
        let method = match operator {
            Operator::Add => "__add__",
            Operator::Sub => "__sub__",
            Operator::Mult => "__mul__",
            Operator::MatMult => "__matmul__",
            Operator::Div => "__truediv__",
            Operator::Mod => "__mod__",
            Operator::Pow => "__pow__",
            Operator::LShift => "__lshift__",
            Operator::RShift => "__rshift__",
            Operator::BitOr => "__or__",
            Operator::BitXor => "__xor__",
            Operator::BitAnd => "__and__",
            Operator::FloorDiv => "__floordiv__",
        };

        let text = |side: &ast::Expr| {
            matches!(
                side,
                ast::Expr::StringLiteral(_) | ast::Expr::FString(_) | ast::Expr::BytesLiteral(_)
            )
        };
        let dividing = matches!(operator, Operator::Div | Operator::FloorDiv | Operator::Mod)
            // `base / "name"` joins a path, and `"%s" % name` formats text
            && !text(right)
            && !(operator == Operator::Mod && text(left));

        let (raises, checked): (&[&str], Vec<String>) = match dividing {
            true if nonzero(right, &self.known()) => (&[], vec!["ZeroDivisionError".into()]),
            true => (&["ZeroDivisionError"], Vec::new()),
            false => (&[], Vec::new()),
        };
        self.op(
            out,
            lower(left),
            &[method],
            raises,
            checked,
            self.shown(at),
            at,
        );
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
        let mut manages = false;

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
                Some("contextmanager" | "asynccontextmanager") => manages = true,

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
        function.manages = manages;
        function.returns = def.returns.as_deref().map(annotation);

        let mut body = &def.body[..];
        if let Some(Stmt::Expr(first)) = body.first()
            && let ast::Expr::StringLiteral(string) = first.value.as_ref()
        {
            function.declared = docstring::declared(string.value.to_str());
            function.stated = docstring::states(string.value.to_str());
            body = &body[1..];
        }

        // `def is_outage(error): return not isinstance(error, X) or ...`, and nothing more
        if let ([Stmt::Return(returned)], [parameter], None, None, [], [], false) = (
            body,
            &parameters.args[..],
            &parameters.vararg,
            &parameters.kwarg,
            &parameters.posonlyargs[..],
            &parameters.kwonlyargs[..],
            def.is_async || !def.decorator_list.is_empty(),
        ) && let Some((value, check)) = returned.value.as_deref().and_then(check_of)
            && value == parameter.parameter.name.id.as_str()
            && isinstance_only(&check)
        {
            function.check = Some(check);
        }

        function.positional = parameters.posonlyargs.len() + parameters.args.len();
        for (position, parameter) in every.enumerate() {
            let parameter = &parameter.parameter;
            function.params.push(parameter.name.id.to_string());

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
            std::mem::take(&mut self.fleeting),
        );
        self.current = index;

        let mut body = Vec::new();
        self.statements(&def.body, &mut body);
        self.funcs[index as usize].body = body;

        (
            self.current,
            self.class,
            self.caught,
            self.facts,
            self.fleeting,
        ) = outer;
    }

    fn class(&mut self, def: &ast::StmtClassDef, out: &mut Vec<Node>) {
        self.statement = def.name.range();
        for decorator in &def.decorator_list {
            self.expression(&decorator.expression, out);
        }

        let mut bases = Vec::new();
        if let Some(arguments) = &def.arguments {
            self.bases = true;
            for base in &arguments.args {
                self.expression(base, out);
                bases.push(lower(base));
            }
            self.bases = false;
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
        let outer = (
            self.class.replace(index),
            std::mem::take(&mut self.facts),
            std::mem::take(&mut self.fleeting),
        );
        self.statements(&def.body, out);
        (self.class, self.facts, self.fleeting) = outer;
    }

    fn with(&mut self, stmt: &ast::StmtWith, out: &mut Vec<Node>) {
        // the header runs to the end of what it enters
        if let Some(last) = stmt.items.last() {
            let header = TextRange::new(stmt.range().start(), last.range().end());
            self.withs.push((header, stmt.range()));
        }

        let mut suppressed = None;
        let mut managers = Vec::new();

        for item in &stmt.items {
            self.statement = item.context_expr.range();
            self.expression(&item.context_expr, out);
            let manager = lower(&item.context_expr);

            if let ast::Expr::Call(call) = &item.context_expr
                && lower(&call.func).last() == Some("suppress")
            {
                suppressed = Some(call.arguments.args.iter().map(lower).collect());
            } else if !manager.unknown() {
                if let Expr::Call(called) = &manager {
                    managers.push(called.as_ref().clone());
                }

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
            None if managers.is_empty() => self.statements(&stmt.body, out),
            None => {
                let mut body = Vec::new();
                self.statements(&stmt.body, &mut body);

                // the first manager is the outermost
                for manager in managers.into_iter().rev() {
                    body = vec![Node::With { manager, body }];
                }
                out.extend(body);
            }
        }
    }

    fn attempt(&mut self, stmt: &ast::StmtTry, out: &mut Vec<Node>) {
        let mut body = Vec::new();
        self.statements(&stmt.body, &mut body);

        let mut handlers = Vec::new();
        for ast::ExceptHandler::ExceptHandler(handler) in &stmt.handlers {
            let classes = handler.type_.as_deref().map(|classes| match classes {
                ast::Expr::Tuple(tuple) => match lower(classes) {
                    Expr::Tuple(members) => members,
                    _ => tuple.elts.iter().map(lower).collect(),
                },
                class => vec![lower(class)],
            });

            if let Some(name) = &handler.name {
                self.bind(&name.id, Bind::Opaque);
            }
            self.caught
                .push(handler.name.as_ref().map(|name| name.id.to_string()));

            let mut handled = Vec::new();
            self.statements(&handler.body, &mut handled);
            handlers.push(Handler {
                classes,
                body: handled,
            });

            self.caught.pop();
        }

        let (mut orelse, mut finally) = (Vec::new(), Vec::new());
        self.statements(&stmt.orelse, &mut orelse);
        self.statements(&stmt.finalbody, &mut finally);

        // a handler's classes are read when something reaches it, and what reading them
        // raises, like a lazy import's, isn't caught by this try's handlers
        for ast::ExceptHandler::ExceptHandler(handler) in &stmt.handlers {
            if let Some(classes) = handler.type_.as_deref() {
                self.statement = classes.range();
                self.expression(classes, out);
            }
        }

        out.push(Node::Try {
            body,
            handlers,
            orelse,
            finally,
        });
    }

    fn raise(&mut self, stmt: &ast::StmtRaise, out: &mut Vec<Node>) {
        let statement = stmt.range();

        // what the checks around it say of the handler's exception, raised again
        let again = |name: &str| {
            let mut checks: Vec<Check> = self
                .facts
                .iter()
                .filter_map(|fact| match fact {
                    Fact::Is(value, check) if value == name => Some(check.clone()),
                    _ => None,
                })
                .collect();

            match checks.len() {
                0 => Raised::Again,
                1 => Raised::Only(checks.remove(0)),
                _ => Raised::Only(Check::All(checks)),
            }
        };

        let what = match stmt.exc.as_deref() {
            None => match self.caught.last() {
                Some(Some(name)) => again(name),
                _ => Raised::Again,
            },
            Some(ast::Expr::Name(name))
                if self
                    .caught
                    .iter()
                    .flatten()
                    .any(|caught| caught == name.id.as_str()) =>
            {
                again(&name.id)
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

                // what's handed in, by which parameter it's for. past a `*args`, that can't be told
                let mut starred = false;
                let positional = call.arguments.args.iter().enumerate().map(|(at, value)| {
                    starred |= value.is_starred_expr();
                    let slot = if starred { Slot::Unknown } else { Slot::At(at) };
                    (slot, value)
                });
                let keywords = call.arguments.keywords.iter().map(|keyword| {
                    let slot = keyword
                        .arg
                        .as_ref()
                        .map_or(Slot::Unknown, |name| Slot::Keyword(name.id.to_string()));
                    (slot, &keyword.value)
                });
                let callbacks = positional
                    .chain(keywords)
                    .map(|(slot, value)| (slot, lower(value)))
                    .filter(|(_, value)| matches!(value, Expr::Name(_) | Expr::Attr(..)));

                let mut args = arguments(&call.arguments);
                args.checked = checked_call(call, &self.walker.facts);
                args.ascii = ascii_encoder(call);
                if !self.walker.external {
                    args.guarded = guarded_call(call, &self.walker.known());
                    self.dunders(call);
                }
                // `re.search(pattern, text)` for each of a list of literal patterns
                if let Some(first) = call.arguments.args.first() {
                    args.literal |=
                        what(first, &self.walker.facts).contains(&Fact::Literal(ANY.into()));
                }

                // a method sits at its own name, so each call of a chain has a place of its own
                let at = match call.func.as_ref() {
                    ast::Expr::Attribute(attribute) => attribute.attr.range(),
                    callee => callee.range(),
                };

                self.out.push(Node::Call {
                    callee: lower(&call.func),
                    args,
                    at,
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

                if subscript.ctx.is_load() {
                    self.walker.item(self.out, subscript, "__getitem__");
                } else if subscript.ctx.is_del() {
                    self.walker.item(self.out, subscript, "__delitem__");
                }

                let value = lower(&subscript.value);
                if subscript.ctx.is_load() && !value.unknown() {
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
                let nesting = self.walker.nesting + 1;
                self.walker.nesting += 1;

                for (index, value) in bool_op.values.iter().enumerate() {
                    self.visit_expr(value);

                    let rest = Touches::of_expressions(&bool_op.values[index + 1..]);
                    let facts = self.walker.made_sure(value, truth);
                    self.walker.hold(facts, &rest, nesting);
                }

                self.walker.nesting -= 1;
                self.walker.fleeting.retain(|(level, _)| *level < nesting);
                self.walker.facts.truncate(depth);
            }

            // a lambda or a generator runs later, when what was checked may not hold
            ast::Expr::Lambda(_) | ast::Expr::Generator(_) => {
                // but the first loop of a generator is over what's there when it's made, and
                // what doesn't hang on any other name can't change before it runs
                let first = match expression {
                    ast::Expr::Generator(generator) => generator
                        .generators
                        .first()
                        .map(|first| each_of(&first.target, &first.iter, &self.walker.facts))
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                let outer = std::mem::replace(
                    &mut self.walker.facts,
                    first.into_iter().filter(Fact::alone).collect(),
                );
                let fleeting = std::mem::take(&mut self.walker.fleeting);
                match expression {
                    ast::Expr::Generator(generator) => {
                        self.comprehension(&generator.generators, &[&generator.elt]);
                    }
                    _ => visitor::walk_expr(self, expression),
                }
                self.walker.facts = outer;
                self.walker.fleeting = fleeting;
            }

            ast::Expr::BinOp(binary) => {
                visitor::walk_expr(self, expression);
                self.walker.arithmetic(
                    self.out,
                    &binary.left,
                    binary.op,
                    &binary.right,
                    binary.range(),
                );
            }

            // `f"{x}"` formats x, which runs its class's `__format__`, `__str__` or `__repr__`
            ast::Expr::FString(fstring) => {
                visitor::walk_expr(self, expression);

                for element in fstring.value.elements() {
                    if let ast::InterpolatedStringElement::Interpolation(interpolation) = element {
                        let methods: &[&str] = match interpolation.conversion {
                            ast::ConversionFlag::None => &["__format__", "__str__", "__repr__"],
                            ast::ConversionFlag::Str => &["__str__", "__repr__"],
                            ast::ConversionFlag::Repr | ast::ConversionFlag::Ascii => &["__repr__"],
                        };
                        self.formats(&interpolation.expression, methods);
                    }
                }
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
    /// what a call of a builtin runs of the project's classes, for `demonic`: `str(x)` runs
    /// x's `__str__`, `len(x)` its `__len__`, and `divmod(a, b)` divides
    fn dunders(&mut self, call: &ast::ExprCall) {
        let ast::Expr::Name(name) = call.func.as_ref() else {
            return;
        };
        let args = &call.arguments.args;

        match (name.id.as_str(), &args[..]) {
            ("str" | "format", [value, ..]) => {
                let methods: &[&str] = match name.id.as_str() {
                    "str" => &["__str__", "__repr__"],
                    _ => &["__format__", "__str__", "__repr__"],
                };
                self.formats(value, methods);
            }
            ("repr" | "ascii", [value]) => self.formats(value, &["__repr__"]),
            ("print", values) => {
                for value in values.iter().filter(|value| !value.is_starred_expr()) {
                    self.formats(value, &["__str__", "__repr__"]);
                }
            }
            ("len" | "next", [value, ..]) => {
                let method = match name.id.as_str() {
                    "len" => "__len__",
                    _ => "__next__",
                };
                let what = format!("{}.{method}()", self.walker.shown(value.range()));
                self.walker.op(
                    self.out,
                    lower(value),
                    &[method],
                    &[],
                    Vec::new(),
                    what,
                    value.range(),
                );
            }
            ("divmod", [left, right]) => {
                self.walker
                    .arithmetic(self.out, left, Operator::FloorDiv, right, call.range());
            }
            _ => {}
        }
    }

    /// turning a value into text, which runs the first of these methods its class has
    fn formats(&mut self, value: &ast::Expr, methods: &[&str]) {
        // what's text already, or a number, has nothing of the project's to run
        if builtin(value).is_some() {
            return;
        }

        let what = format!("{}.{}()", self.walker.shown(value.range()), methods[0]);
        self.walker.op(
            self.out,
            lower(value),
            methods,
            &[],
            Vec::new(),
            what,
            value.range(),
        );
    }

    /// walk an expression with what a check made sure of, less what the expression undoes
    fn checked(&mut self, test: &ast::Expr, truth: bool, expression: &ast::Expr) {
        let depth = self.walker.facts.len();
        let touches = Touches::of_expressions(std::slice::from_ref(expression));

        let facts = self.walker.made_sure(test, truth);
        let nesting = self.walker.nesting + 1;
        self.walker.hold(facts, &touches, nesting);

        self.walker.nesting += 1;
        self.visit_expr(expression);
        self.walker.nesting -= 1;
        self.walker.fleeting.retain(|(level, _)| *level < nesting);
        self.walker.facts.truncate(depth);
    }

    /// `[p.relative_to(b) for p in ps if p.is_relative_to(b)]`: each `if` makes sure of
    /// something for what comes after it
    fn comprehension(&mut self, generators: &[ast::Comprehension], elements: &[&ast::Expr]) {
        let depth = self.walker.facts.len();

        for (index, generator) in generators.iter().enumerate() {
            self.visit_expr(&generator.iter);
            self.walker.iterate(self.out, &generator.iter);
            let each = Expr::Each(Box::new(lower(&generator.iter)));
            let length = each_length(&generator.iter);
            self.walker
                .unpacking(self.out, &generator.target, each, None, length);
            self.walker.bind_each(&generator.target, &generator.iter);
            self.visit_expr(&generator.target);

            let mut rest = Touches::of_expressions(&generator.ifs);
            for later in &generators[index + 1..] {
                rest.walk_comprehension(later);
            }
            for element in elements {
                rest.visit_expr(element);
            }
            let facts = each_of(&generator.target, &generator.iter, &self.walker.facts);
            self.walker
                .facts
                .extend(facts.into_iter().filter(|fact| rest.keeps(fact)));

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

                let facts = self.walker.made_sure(condition, true);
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
    /// `isinstance(e, X)` or `is_outage(e)` came out as said, so `raise e` raises what passes
    Is(String, Check),
    /// everything going over the first gives is what the fact says of `*`
    Each(String, Box<Fact>),
    /// the name of a directory's entry, never a path of its own, so joining it onto a path
    /// keeps what that path was under
    Entry(String),
    /// a constant written out in the source
    Literal(String),
    /// the first was taken from the second, so whatever's in it is in the second too
    Within(String, String),
    /// a number that isn't 0, so dividing by it can't fail
    NonZero(String),
    /// a container with at least so many in it: `len(xs) >= 2`. `Filled` is at least 1
    AtLeast(String, u64),
    /// a container with exactly so many in it: `len(xs) == 2`
    Exactly(String, u64),
    /// a container with at most so many in it: `len(text) <= 9`
    AtMost(String, u64),
    /// the first is an index of the second, from 0 to one short of its length
    InRange(String, String),
    /// a key of the second, from going over it: `for key in table`
    Key(String, String),
    /// text that's all decimal digits, which `float()` reads, and `int()` too if there are
    /// few enough of them. `isdigit()` isn't enough: `²` is a digit, and not one either reads
    Decimal(String),
}

/// what stands for each thing a container holds, in a fact about all of them
const ANY: &str = "*";

impl Fact {
    /// whether it's a fact about this value, that another value it's passed on to has too
    fn about(&self, name: &str) -> bool {
        match self {
            Fact::Relative(value, _)
            | Fact::Filled(value)
            | Fact::Each(value, _)
            | Fact::Entry(value)
            | Fact::Literal(value) => value == name,
            _ => false,
        }
    }

    /// the same fact, of another value
    fn of(&self, name: &str) -> Option<Fact> {
        Some(match self {
            Fact::Relative(_, base) => Fact::Relative(name.into(), base.clone()),
            Fact::Filled(_) => Fact::Filled(name.into()),
            Fact::Each(_, each) => Fact::Each(name.into(), each.clone()),
            Fact::Entry(_) => Fact::Entry(name.into()),
            Fact::Literal(_) => Fact::Literal(name.into()),
            _ => return None,
        })
    }

    /// whether it rests on nothing that can change: a name's or a literal's text can't
    fn alone(&self) -> bool {
        match self {
            Fact::Entry(_) | Fact::Literal(_) => true,
            Fact::Each(_, each) => each.alone(),
            _ => false,
        }
    }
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
    if let Some((value, check)) = check_of(test) {
        let check = match truth {
            true => check,
            false => Check::Not(Box::new(check)),
        };
        facts.push(Fact::Is(value, check));
    }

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
                (ast::Expr::Attribute(attribute), [])
                    if attribute.attr.id.as_str() == "isdecimal" =>
                {
                    facts.extend(text(&attribute.value).map(Fact::Decimal));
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

            if truth {
                compared(left, compare.ops[0], right, facts);
            } else if let Some(op) = negated(compare.ops[0]) {
                compared(left, op, right, facts);
            }
        }

        // `0 <= i < len(xs)`
        ast::Expr::Compare(compare) if truth && compare.ops.len() == 2 => {
            let [low, index, high] = &compare.operands[..] else {
                return;
            };
            let from_zero = match compare.ops[0] {
                ast::CmpOp::LtE => signed(low).is_some_and(|low| low >= 0.0),
                ast::CmpOp::Lt => signed(low).is_some_and(|low| low >= -1.0),
                _ => false,
            };
            if from_zero
                && compare.ops[1] == ast::CmpOp::Lt
                && let (Some(index), Some(container)) = (text(index), length_of(high))
            {
                facts.push(Fact::InRange(index, container));
            }
        }

        ast::Expr::Name(_) | ast::Expr::Attribute(_) if truth => {
            facts.extend(text(test).map(Fact::Filled));
        }

        _ => {}
    }
}

/// the comparison that's true when this one is false
fn negated(op: ast::CmpOp) -> Option<ast::CmpOp> {
    Some(match op {
        ast::CmpOp::Eq => ast::CmpOp::NotEq,
        ast::CmpOp::NotEq => ast::CmpOp::Eq,
        ast::CmpOp::Lt => ast::CmpOp::GtE,
        ast::CmpOp::LtE => ast::CmpOp::Gt,
        ast::CmpOp::Gt => ast::CmpOp::LtE,
        ast::CmpOp::GtE => ast::CmpOp::Lt,
        _ => return None,
    })
}

/// a number written out, signed: `3`, `-1`, `0.5`
fn signed(expression: &ast::Expr) -> Option<f64> {
    match expression {
        ast::Expr::NumberLiteral(number) => match &number.value {
            Number::Int(int) => int.as_i64().map(|int| int as f64),
            Number::Float(float) => Some(*float),
            Number::Complex { .. } => None,
        },
        ast::Expr::UnaryOp(unary) if unary.op == ast::UnaryOp::USub => {
            signed(&unary.operand).map(|number| -number)
        }
        _ => None,
    }
}

/// what `len(xs)` is the length of
fn length_of(expression: &ast::Expr) -> Option<String> {
    match expression {
        ast::Expr::Call(call)
            if matches!(call.func.as_ref(), ast::Expr::Name(name) if name.id.as_str() == "len")
                && call.arguments.keywords.is_empty()
                && call.arguments.args.len() == 1 =>
        {
            text(&call.arguments.args[0])
        }
        _ => None,
    }
}

/// what a comparison that came out true makes sure of, for `demonic`: that a number isn't
/// 0, and how long a container is. whichever side the number is written on
fn compared(left: &ast::Expr, op: ast::CmpOp, right: &ast::Expr, facts: &mut Vec<Fact>) {
    use ast::CmpOp::{Eq, Gt, GtE, Lt, LtE, NotEq};

    let (value, op, bound) = match (signed(left), signed(right)) {
        (None, Some(bound)) => (left, op, bound),
        (Some(bound), None) => {
            let flipped = match op {
                Lt => Gt,
                LtE => GtE,
                Gt => Lt,
                GtE => LtE,
                op => op,
            };
            (right, flipped, bound)
        }
        _ => return,
    };

    // what it rules 0 out of
    let nonzero = match op {
        NotEq => bound == 0.0,
        Eq => bound != 0.0,
        Gt => bound >= 0.0,
        GtE => bound > 0.0,
        Lt => bound <= 0.0,
        LtE => bound < 0.0,
        _ => false,
    };

    match length_of(value) {
        Some(container) => {
            let least = match op {
                Eq | GtE => bound,
                Gt => bound + 1.0,
                _ => 0.0,
            };
            // a length is a whole number, and `Filled` already says at least one
            if least >= 1.0 && least.fract() == 0.0 {
                facts.push(Fact::AtLeast(container.clone(), least as u64));
            }
            if op == Eq && bound >= 0.0 && bound.fract() == 0.0 {
                facts.push(Fact::Exactly(container.clone(), bound as u64));
            }
            let most = match op {
                Eq | LtE => bound,
                Lt => bound - 1.0,
                _ => -1.0,
            };
            if most >= 0.0 && most.fract() == 0.0 {
                facts.push(Fact::AtMost(container, most as u64));
            }
        }
        None if nonzero => facts.extend(text(value).map(Fact::NonZero)),
        None => {}
    }
}

/// a test that's all checks of one name, and that name: `isinstance(e, X)`, `f(e)`, and
/// those joined by `and`, `or` and `not`
fn check_of(test: &ast::Expr) -> Option<(String, Check)> {
    match test {
        ast::Expr::BoolOp(bool_op) => {
            let mut name = None;
            let mut checks = Vec::new();
            for value in &bool_op.values {
                let (value, check) = check_of(value)?;
                if name.get_or_insert_with(|| value.clone()) != &value {
                    return None;
                }
                checks.push(check);
            }

            let check = match bool_op.op {
                ast::BoolOp::And => Check::All(checks),
                ast::BoolOp::Or => Check::Any(checks),
            };
            Some((name?, check))
        }

        ast::Expr::UnaryOp(unary) if unary.op == ast::UnaryOp::Not => {
            let (value, check) = check_of(&unary.operand)?;
            Some((value, Check::Not(Box::new(check))))
        }

        ast::Expr::Call(call) if call.arguments.keywords.is_empty() => {
            match (call.func.as_ref(), &call.arguments.args[..]) {
                (ast::Expr::Name(function), [ast::Expr::Name(value), classes])
                    if function.id.as_str() == "isinstance" =>
                {
                    let classes = match classes {
                        ast::Expr::Tuple(tuple) => tuple.elts.iter().map(lower).collect(),
                        class => vec![lower(class)],
                    };
                    Some((value.id.to_string(), Check::Is(classes)))
                }
                (function, [ast::Expr::Name(value)]) => {
                    Some((value.id.to_string(), Check::Calls(lower(function))))
                }
                _ => None,
            }
        }

        _ => None,
    }
}

/// whether a check is isinstance checks alone, with no calls of other functions
fn isinstance_only(check: &Check) -> bool {
    match check {
        Check::Is(_) => true,
        Check::Calls(_) => false,
        Check::Not(check) => isinstance_only(check),
        Check::All(checks) | Check::Any(checks) => checks.iter().all(isinstance_only),
    }
}

/// the paths a path is under, itself among them, as `text` writes them
fn bases(path: &ast::Expr, facts: &[Fact]) -> Vec<String> {
    let mut bases: Vec<String> = text(path).into_iter().collect();
    bases.extend(what(path, facts).into_iter().filter_map(|fact| match fact {
        Fact::Relative(_, base) => Some(base),
        _ => None,
    }));

    bases
}

/// whether joining something onto a path keeps the path under where it was: a directory
/// entry's name, or a relative path written out
fn entry(part: &ast::Expr, facts: &[Fact]) -> bool {
    match part {
        ast::Expr::StringLiteral(string) => {
            let text = string.value.to_str();
            !text.starts_with(['/', '\\']) && !text.contains(':')
        }
        part => what(part, facts).contains(&Fact::Entry(ANY.into())),
    }
}

/// what's known of a value where it's written, as facts about `*`
///
/// a name's facts about the container it is aren't passed on: another name for the same
/// list could change it without this one seeing
fn what(value: &ast::Expr, facts: &[Fact]) -> Vec<Fact> {
    let mut known = Vec::new();

    match value {
        ast::Expr::Name(_) | ast::Expr::Attribute(_) => {
            if let Some(name) = text(value) {
                let passed = facts.iter().filter(|fact| {
                    fact.about(&name) && !matches!(fact, Fact::Each(..) | Fact::Filled(_))
                });
                known.extend(passed.filter_map(|fact| fact.of(ANY)));
            }
        }

        // `Path(current)` is the same path
        ast::Expr::Call(call)
            if call.arguments.keywords.is_empty()
                && call.arguments.args.len() == 1
                && matches!(
                    lower(&call.func).last(),
                    Some(
                        "Path"
                            | "PurePath"
                            | "PosixPath"
                            | "PurePosixPath"
                            | "WindowsPath"
                            | "PureWindowsPath"
                    )
                ) =>
        {
            let path = what(&call.arguments.args[0], facts);
            known.extend(
                path.into_iter()
                    .filter(|fact| matches!(fact, Fact::Relative(..) | Fact::Entry(_))),
            );
        }

        // `here.joinpath(name)` is under here, and under whatever here is under
        ast::Expr::Call(call)
            if call.arguments.keywords.is_empty()
                && !call.arguments.args.is_empty()
                && call.arguments.args.iter().all(|part| entry(part, facts))
                && let ast::Expr::Attribute(attribute) = call.func.as_ref()
                && attribute.attr.id.as_str() == "joinpath" =>
        {
            let under = bases(&attribute.value, facts);
            known.extend(
                under
                    .into_iter()
                    .map(|base| Fact::Relative(ANY.into(), base)),
            );
        }
        ast::Expr::BinOp(binary) if binary.op == Operator::Div && entry(&binary.right, facts) => {
            let under = bases(&binary.left, facts);
            known.extend(
                under
                    .into_iter()
                    .map(|base| Fact::Relative(ANY.into(), base)),
            );
        }

        _ => {}
    }

    if literal(value) {
        known.push(Fact::Literal(ANY.into()));
    }

    // a container made right here, which nothing else holds
    if let Some(each) = fresh(value, facts) {
        known.extend(
            each.into_iter()
                .map(|each| Fact::Each(ANY.into(), Box::new(each))),
        );
        if filled(value, facts) {
            known.push(Fact::Filled(ANY.into()));
        }
    }

    known
}

/// what's known of each thing in a container made right here: a list, a comprehension, a
/// `sorted()` of something, or a directory's listing
fn fresh(value: &ast::Expr, facts: &[Fact]) -> Option<Vec<Fact>> {
    match value {
        ast::Expr::List(list) => Some(shared(&list.elts, facts)),
        ast::Expr::Set(set) => Some(shared(&set.elts, facts)),
        ast::Expr::Tuple(tuple) => Some(shared(&tuple.elts, facts)),
        ast::Expr::ListComp(comprehension) => Some(comprehended(
            &comprehension.generators,
            &comprehension.elt,
            facts,
        )),
        ast::Expr::SetComp(comprehension) => Some(comprehended(
            &comprehension.generators,
            &comprehension.elt,
            facts,
        )),

        // `set(a) | set(b)`, `a + b`
        ast::Expr::BinOp(binary) if matches!(binary.op, Operator::BitOr | Operator::Add) => {
            let right = elements(&binary.right, facts);
            let left = elements(&binary.left, facts);
            Some(
                left.into_iter()
                    .filter(|fact| right.contains(fact))
                    .collect(),
            )
        }

        ast::Expr::Call(call) => match (call.func.as_ref(), &call.arguments.args[..]) {
            // the same things, in another container or order
            (ast::Expr::Name(name), [values])
                if matches!(
                    name.id.as_str(),
                    "sorted" | "list" | "tuple" | "set" | "frozenset"
                ) && (name.id.as_str() == "sorted" || call.arguments.keywords.is_empty()) =>
            {
                Some(elements(values, facts))
            }

            // `base.glob()`, `base.rglob()` and `base.iterdir()` join what they find onto base
            (ast::Expr::Attribute(attribute), _)
                if matches!(attribute.attr.id.as_str(), "glob" | "rglob" | "iterdir") =>
            {
                let under = bases(&attribute.value, facts);
                Some(
                    under
                        .into_iter()
                        .map(|base| Fact::Relative(ANY.into(), base))
                        .collect(),
                )
            }
            (callee, [_]) if lower(callee).last() == Some("listdir") => {
                Some(vec![Fact::Entry(ANY.into())])
            }
            _ => None,
        },

        _ => None,
    }
}

/// what's known of every member of a list, set or tuple written out
fn shared(members: &[ast::Expr], facts: &[Fact]) -> Vec<Fact> {
    let mut each: Option<Vec<Fact>> = None;

    for member in members {
        let known = match member {
            ast::Expr::Starred(starred) => elements(&starred.value, facts),
            member => what(member, facts),
        };
        each = Some(match each {
            None => known,
            Some(each) => each
                .into_iter()
                .filter(|fact| known.contains(fact))
                .collect(),
        });
    }

    each.unwrap_or_default()
}

/// what's known of each thing going over a value gives, as facts about `*`
fn elements(value: &ast::Expr, facts: &[Fact]) -> Vec<Fact> {
    match value {
        ast::Expr::Name(_) | ast::Expr::Attribute(_) => {
            let Some(name) = text(value) else {
                return Vec::new();
            };
            facts
                .iter()
                .filter_map(|fact| match fact {
                    Fact::Each(container, each) if *container == name => {
                        Some(each.as_ref().clone())
                    }
                    _ => None,
                })
                .collect()
        }

        ast::Expr::Generator(generator) => {
            comprehended(&generator.generators, &generator.elt, facts)
        }

        ast::Expr::Call(call) => match (call.func.as_ref(), &call.arguments.args[..]) {
            (ast::Expr::Name(name), [values])
                if name.id.as_str() == "reversed" && call.arguments.keywords.is_empty() =>
            {
                elements(values, facts)
            }
            // a tuple zip() gives has one item for each of what it's given, and it gives
            // nothing when it's given nothing
            (ast::Expr::Name(name), _) if name.id.as_str() == "zip" => {
                vec![Fact::Filled(ANY.into())]
            }
            _ => fresh(value, facts).unwrap_or_default(),
        },

        value => fresh(value, facts).unwrap_or_default(),
    }
}

/// the facts known inside a comprehension, with each of its loops' targets bound
fn inside(generators: &[ast::Comprehension], facts: &[Fact]) -> Vec<Fact> {
    let mut known = facts.to_vec();

    for generator in generators {
        let each = each_of(&generator.target, &generator.iter, &known);
        let bound = Touches::of_expressions(std::slice::from_ref(&generator.target));
        known.retain(|fact| bound.keeps(fact));
        known.extend(each);
    }

    known
}

/// what's known of each thing a comprehension gives
fn comprehended(
    generators: &[ast::Comprehension],
    element: &ast::Expr,
    facts: &[Fact],
) -> Vec<Fact> {
    what(element, &inside(generators, facts))
}

/// whether going over a value is sure to give something, so `min()` and `max()` of it are
/// of something
fn filled(value: &ast::Expr, facts: &[Fact]) -> bool {
    let written = |members: &[ast::Expr]| {
        members.iter().any(|member| match member {
            ast::Expr::Starred(starred) => filled(&starred.value, facts),
            _ => true,
        })
    };
    // every loop goes round at least once, and nothing's left out
    let comprehension = |generators: &[ast::Comprehension]| {
        generators.iter().enumerate().all(|(index, generator)| {
            generator.ifs.is_empty()
                && filled(&generator.iter, &inside(&generators[..index], facts))
        })
    };

    match value {
        ast::Expr::List(list) => written(&list.elts),
        ast::Expr::Set(set) => written(&set.elts),
        ast::Expr::Tuple(tuple) => written(&tuple.elts),
        ast::Expr::ListComp(list) => comprehension(&list.generators),
        ast::Expr::SetComp(set) => comprehension(&set.generators),
        ast::Expr::Generator(generator) => comprehension(&generator.generators),

        ast::Expr::BinOp(binary) if matches!(binary.op, Operator::BitOr | Operator::Add) => {
            filled(&binary.left, facts) || filled(&binary.right, facts)
        }

        ast::Expr::Call(call) => match (call.func.as_ref(), &call.arguments.args[..]) {
            (ast::Expr::Name(name), [values])
                if matches!(
                    name.id.as_str(),
                    "sorted" | "list" | "tuple" | "set" | "frozenset" | "reversed"
                ) && (name.id.as_str() == "sorted" || call.arguments.keywords.is_empty()) =>
            {
                filled(values, facts)
            }
            _ => false,
        },

        value => text(value).is_some_and(|name| facts.contains(&Fact::Filled(name))),
    }
}

/// what binding a loop's target to each thing gone over makes sure of
fn each_of(target: &ast::Expr, iter: &ast::Expr, facts: &[Fact]) -> Vec<Fact> {
    match target {
        ast::Expr::Name(name) => {
            let mut known: Vec<Fact> = elements(iter, facts)
                .into_iter()
                .filter_map(|fact| fact.of(&name.id))
                .collect();
            known.extend(
                indices(iter).map(|container| Fact::InRange(name.id.to_string(), container)),
            );
            // going over a mapping, or its `keys()`, gives its keys
            let mapping = match iter {
                ast::Expr::Call(call)
                    if call.arguments.args.is_empty()
                        && call.arguments.keywords.is_empty()
                        && let ast::Expr::Attribute(attribute) = call.func.as_ref()
                        && attribute.attr.id.as_str() == "keys" =>
                {
                    text(&attribute.value)
                }
                iter => text(iter),
            };
            known.extend(mapping.map(|container| Fact::Key(name.id.to_string(), container)));
            known
        }

        ast::Expr::Tuple(tuple) => {
            let ast::Expr::Call(call) = iter else {
                return Vec::new();
            };
            let arguments = &call.arguments.args;

            match (lower(&call.func).last(), &tuple.elts[..], &arguments[..]) {
                (Some("enumerate"), [index, each], [values])
                    if call.arguments.keywords.is_empty() =>
                {
                    let mut known = each_of(each, values, facts);
                    if let (ast::Expr::Name(index), Some(values)) = (index, text(values)) {
                        known.push(Fact::InRange(index.id.to_string(), values));
                    }
                    known
                }

                // `os.walk(top)` and `top.walk()` give each directory under top, and the
                // names of what's in it
                (
                    Some("walk"),
                    [
                        ast::Expr::Name(directory),
                        ast::Expr::Name(directories),
                        ast::Expr::Name(files),
                    ],
                    _,
                ) => {
                    let top = match (&arguments[..], call.func.as_ref()) {
                        ([top], _) => top,
                        ([], ast::Expr::Attribute(attribute)) => attribute.value.as_ref(),
                        _ => return Vec::new(),
                    };

                    let mut known: Vec<Fact> = bases(top, facts)
                        .into_iter()
                        .map(|base| Fact::Relative(directory.id.to_string(), base))
                        .collect();
                    for names in [directories, files] {
                        let entry = Box::new(Fact::Entry(ANY.into()));
                        known.push(Fact::Each(names.id.to_string(), entry));
                    }
                    known
                }

                _ => Vec::new(),
            }
        }

        _ => Vec::new(),
    }
}

/// what `range(len(xs))` gives the indices of
fn indices(iter: &ast::Expr) -> Option<String> {
    let ast::Expr::Call(call) = iter else {
        return None;
    };
    if !matches!(call.func.as_ref(), ast::Expr::Name(name) if name.id.as_str() == "range")
        || !call.arguments.keywords.is_empty()
    {
        return None;
    }

    match &call.arguments.args[..] {
        [high] => length_of(high),
        [low, high] if signed(low).is_some_and(|low| low >= 0.0) => length_of(high),
        _ => None,
    }
}

/// what binding a name to a value makes sure of
fn assigned_facts(name: &str, value: &ast::Expr, facts: &[Fact]) -> Vec<Fact> {
    let mut known: Vec<Fact> = what(value, facts)
        .into_iter()
        .filter_map(|fact| fact.of(name))
        .collect();

    // `busy = [s for s in steps if s.busy]` has nothing that steps doesn't
    let generators = match value {
        ast::Expr::ListComp(list) => Some(&list.generators),
        ast::Expr::SetComp(set) => Some(&set.generators),
        _ => None,
    };
    if let Some([generator]) = generators.map(Vec::as_slice)
        && let Some(whole) = text(&generator.iter)
    {
        known.push(Fact::Within(name.into(), whole));
    }

    known
}

/// the classes the checks around a call, and where its values came from, rule out
fn checked_call(call: &ast::ExprCall, facts: &[Fact]) -> Vec<String> {
    let keywords = |allowed: &[&str]| {
        call.arguments.keywords.iter().all(|keyword| {
            keyword
                .arg
                .as_ref()
                .is_some_and(|name| allowed.contains(&name.as_str()))
        })
    };

    let ruled_out = match (call.func.as_ref(), &call.arguments.args[..]) {
        (ast::Expr::Attribute(attribute), [other])
            if attribute.attr.id.as_str() == "relative_to" && keywords(&[]) =>
        {
            text(other).is_some_and(|other| bases(&attribute.value, facts).contains(&other))
        }
        (ast::Expr::Name(name), [values])
            if matches!(name.id.as_str(), "min" | "max") && keywords(&["key"]) =>
        {
            filled(values, facts)
        }
        _ => parses(call, facts),
    };

    match ruled_out {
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

/// how many a container has at least, as the checks around it say
fn at_least(container: &str, facts: &[Fact]) -> u64 {
    facts
        .iter()
        .filter_map(|fact| match fact {
            Fact::Filled(name) if name == container => Some(1),
            Fact::AtLeast(name, least) | Fact::Exactly(name, least) if name == container => {
                Some(*least)
            }
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// how many a container has, if a check said exactly
fn exactly(container: &str, facts: &[Fact]) -> Option<usize> {
    facts.iter().find_map(|fact| match fact {
        Fact::Exactly(name, length) if name == container => Some(*length as usize),
        _ => None,
    })
}

/// the index a subscript is, if it's a whole number written out
fn index(slice: &ast::Expr) -> Option<i64> {
    signed(slice)
        .filter(|index| index.fract() == 0.0)
        .map(|index| index as i64)
}

/// how long what an assignment unpacks is, from how it's written: `1, 2`,
/// `text.partition("=")`, `divmod(a, b)`
fn written_length(value: &ast::Expr) -> Option<usize> {
    match value {
        ast::Expr::Tuple(ast::ExprTuple { elts, .. })
        | ast::Expr::List(ast::ExprList { elts, .. })
            if !elts.iter().any(ast::Expr::is_starred_expr) =>
        {
            Some(elts.len())
        }
        ast::Expr::Call(call) => match call.func.as_ref() {
            ast::Expr::Attribute(attribute)
                if matches!(attribute.attr.id.as_str(), "partition" | "rpartition") =>
            {
                Some(3)
            }
            ast::Expr::Name(name) if name.id.as_str() == "divmod" => Some(2),
            _ => None,
        },
        _ => None,
    }
}

/// how long each of what a loop goes over is, from how it's written: `enumerate(xs)`,
/// `zip(a, b)`, `d.items()`
fn each_length(values: &ast::Expr) -> Option<usize> {
    let ast::Expr::Call(call) = values else {
        return None;
    };
    let args = &call.arguments.args;

    match call.func.as_ref() {
        ast::Expr::Name(name) if name.id.as_str() == "enumerate" => Some(2),
        ast::Expr::Name(name)
            if name.id.as_str() == "zip" && !args.iter().any(ast::Expr::is_starred_expr) =>
        {
            Some(args.len())
        }
        ast::Expr::Attribute(attribute)
            if attribute.attr.id.as_str() == "items" && args.is_empty() =>
        {
            Some(2)
        }
        _ => None,
    }
}

/// what the checks around `xs[i]` rule out, for `demonic`. a slice of a builtin is never
/// out of range, an index written out is in range of what's at least that long, and a key
/// is in what it was checked to be in
fn checked_item(subscript: &ast::ExprSubscript, facts: &[Fact]) -> Vec<String> {
    let every = vec!["IndexError".to_string(), "KeyError".to_string()];
    if subscript.slice.is_slice_expr() {
        return every;
    }
    let Some(container) = text(&subscript.value) else {
        return Vec::new();
    };

    // going over it gives its keys, if it's a mapping
    if let Some(key) = text(&subscript.slice)
        && facts.contains(&Fact::Key(key, container.clone()))
    {
        return vec!["KeyError".to_string()];
    }

    let ruled_out = match index(&subscript.slice) {
        Some(index) => {
            let needed = if index >= 0 { index + 1 } else { -index };
            at_least(&container, facts) >= needed as u64
        }
        None => text(&subscript.slice).is_some_and(|key| {
            facts.contains(&Fact::Contains(key.clone(), container.clone()))
                || facts.contains(&Fact::InRange(key, container))
        }),
    };

    match ruled_out {
        true => every,
        false => Vec::new(),
    }
}

/// whether a divisor can't be 0: a number written out that isn't, a name checked not to
/// be, the length of what's checked to have something in it, or `max(1, n)`
fn nonzero(divisor: &ast::Expr, facts: &[Fact]) -> bool {
    if let Some(number) = signed(divisor) {
        return number != 0.0;
    }

    match divisor {
        ast::Expr::Call(_) if length_of(divisor).is_some() => {
            length_of(divisor).is_some_and(|container| at_least(&container, facts) >= 1)
        }
        ast::Expr::Call(call) if matches!(call.func.as_ref(), ast::Expr::Name(name) if name.id.as_str() == "max") => {
            call.arguments
                .args
                .iter()
                .any(|argument| signed(argument).is_some_and(|number| number > 0.0))
        }
        divisor => text(divisor).is_some_and(|name| {
            facts.contains(&Fact::NonZero(name.clone())) || facts.contains(&Fact::Filled(name))
        }),
    }
}

/// whether `float(text)` or `int(text)` can't fail to parse what it's given, as a check of
/// `text.isdecimal()` says. `int()` refuses more digits than python's limit, which can be
/// set as low as 640, so for it the text has to be checked to be no longer than that too
fn parses(call: &ast::ExprCall, facts: &[Fact]) -> bool {
    /// the lowest `sys.set_int_max_str_digits()` takes
    const DIGITS: u64 = 640;

    let (ast::Expr::Name(name), [value]) = (call.func.as_ref(), &call.arguments.args[..]) else {
        return false;
    };
    let Some(value) = text(value).filter(|_| call.arguments.keywords.is_empty()) else {
        return false;
    };
    let short = || {
        facts.iter().any(|fact| {
            matches!(fact, Fact::AtMost(text, most) | Fact::Exactly(text, most) if *text == value && *most <= DIGITS)
        })
    };

    facts.contains(&Fact::Decimal(value.clone()))
        && match name.id.as_str() {
            "float" => true,
            "int" => short(),
            _ => false,
        }
}

/// what the checks around a method call rule out, for `demonic`: `xs.pop()` inside
/// `if xs:`, `xs.remove(x)` inside `if x in xs:`
fn guarded_call(call: &ast::ExprCall, facts: &[Fact]) -> Vec<String> {
    // a check undone later in the block still holds up to there
    if parses(call, facts) {
        return vec!["ValueError".into()];
    }

    let ast::Expr::Attribute(attribute) = call.func.as_ref() else {
        return Vec::new();
    };
    let Some(owner) = text(&attribute.value) else {
        return Vec::new();
    };
    if !call.arguments.keywords.is_empty() {
        return Vec::new();
    }

    let ruled_out = match (attribute.attr.id.as_str(), &call.arguments.args[..]) {
        ("pop" | "popitem" | "popleft", []) => at_least(&owner, facts) >= 1,
        ("pop", [position]) if index(position).is_some() => {
            let position = index(position).unwrap_or_default();
            let needed = if position >= 0 {
                position + 1
            } else {
                -position
            };
            at_least(&owner, facts) >= needed as u64
        }
        ("pop" | "remove" | "index" | "rindex", [value]) => {
            text(value).is_some_and(|value| facts.contains(&Fact::Contains(value, owner.clone())))
        }
        _ => false,
    };

    match ruled_out {
        true => ["IndexError", "KeyError", "ValueError"]
            .map(String::from)
            .to_vec(),
        false => Vec::new(),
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
    /// containers that may be shorter now: what's in `emptied`, less `xs[i] = x`, which
    /// changes a member and not the length
    resized: Vec<String>,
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

        // taken out of, handed on, or added to by a method of its own
        let changed = |a: &str| {
            self.emptied.iter().any(|b| covers(b, a))
                || self.handed.iter().any(|b| covers(b, a))
                || self.called.iter().any(|b| covers(b, a))
        };

        match fact {
            Fact::Relative(path, other) => !bound(path) && !bound(other),
            Fact::Is(value, _) | Fact::Entry(value) | Fact::Literal(value) => !bound(value),
            Fact::Each(container, each) => {
                !bound(container) && !changed(container) && self.keeps(each)
            }
            Fact::Within(part, whole) => {
                !bound(part) && !bound(whole) && !changed(part) && !changed(whole)
            }
            Fact::NonZero(value) | Fact::Decimal(value) => {
                !bound(value) && !self.called.iter().any(|b| b != value && covers(b, value))
            }
            Fact::AtLeast(container, _)
            | Fact::Exactly(container, _)
            | Fact::AtMost(container, _)
            | Fact::InRange(_, container) => {
                let index = match fact {
                    Fact::InRange(index, _) => Some(index.as_str()),
                    _ => None,
                };
                // growing it keeps it at least as long, but not exactly or at most as long
                let grown = matches!(fact, Fact::Exactly(..) | Fact::AtMost(..))
                    && self.called.iter().any(|b| b == container);

                !bound(container)
                    && !index.is_some_and(bound)
                    && !grown
                    && !self.resized.iter().any(|b| covers(b, container))
                    && !self.handed.iter().any(|b| covers(b, container))
                    && !self
                        .called
                        .iter()
                        .any(|b| b != container && covers(b, container))
            }
            Fact::Contains(_, container) | Fact::Key(_, container) | Fact::Filled(container) => {
                let key = match fact {
                    Fact::Contains(key, _) | Fact::Key(key, _) => Some(key.as_str()),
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

            // `more = paths` is another name for the same list, which may change it
            Stmt::Assign(ast::StmtAssign { value, .. })
            | Stmt::AnnAssign(ast::StmtAnnAssign {
                value: Some(value), ..
            }) if matches!(value.as_ref(), ast::Expr::Name(_) | ast::Expr::Attribute(_)) => {
                self.handed.extend(text(value))
            }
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
                if subscript.ctx.is_del() || subscript.slice.is_slice_expr() {
                    self.resized.extend(text(&subscript.value));
                }
            }
            ast::Expr::Call(call) => {
                if let ast::Expr::Attribute(attribute) = call.func.as_ref()
                    && let Some(owner) = text(&attribute.value)
                {
                    match EMPTIES.contains(&attribute.attr.id.as_str()) {
                        true => {
                            self.resized.push(owner.clone());
                            self.emptied.push(owner);
                        }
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

/// typing's forms that are written like a class with parameters, and aren't one
const FORMS: &[&str] = &[
    "Union",
    "Optional",
    "Literal",
    "Callable",
    "Type",
    "Annotated",
    "Final",
    "ClassVar",
    "Required",
    "NotRequired",
    "ReadOnly",
    "TypeGuard",
    "TypeIs",
    "Concatenate",
    "Unpack",
    "Generic",
    "Protocol",
];

/// whether a subscript of this is the class with its parameters given, as
/// `Connection[DictRow]` is Connection: a name in CapWords that isn't one of typing's forms
fn generic(class: &ast::Expr) -> bool {
    let name = match class {
        ast::Expr::Name(name) => name.id.as_str(),
        ast::Expr::Attribute(attribute) => attribute.attr.id.as_str(),
        _ => return false,
    };

    name.starts_with(char::is_uppercase)
        && name.chars().any(char::is_lowercase)
        && !FORMS.contains(&name)
}

/// an expression as name resolution sees it
fn lower(expression: &ast::Expr) -> Expr {
    match expression {
        // `SignedIn = Annotated[Visitor, Depends(...)]` names Visitor, as it would in an
        // annotation
        ast::Expr::Subscript(subscript)
            if matches!(&*subscript.value, ast::Expr::Name(name) if name.id.as_str() == "Annotated")
                || matches!(&*subscript.value, ast::Expr::Attribute(attribute) if attribute.attr.as_str() == "Annotated") =>
        {
            annotation(expression)
        }
        ast::Expr::Subscript(subscript) if generic(&subscript.value) => lower(&subscript.value),
        ast::Expr::Subscript(subscript) if subscript.slice.is_slice_expr() => {
            Expr::Sliced(Box::new(lower(&subscript.value)))
        }
        ast::Expr::Subscript(subscript) => {
            Expr::Nth(Box::new(lower(&subscript.value)), index(&subscript.slice))
        }
        ast::Expr::Name(name) => Expr::Name(name.id.to_string()),
        ast::Expr::Attribute(attribute) => Expr::Attr(
            Box::new(lower(&attribute.value)),
            attribute.attr.id.to_string(),
        ),
        // `cast(T, x)` is a T, to `demonic`. the others go on as they did
        ast::Expr::Call(call)
            if lower(&call.func).last() == Some("cast")
                && call.arguments.args.len() == 2
                && call.arguments.keywords.is_empty()
                && !call.arguments.args.iter().any(ast::Expr::is_starred_expr) =>
        {
            Expr::Demonic(
                Box::new(Expr::Annotated(Box::new(annotation(
                    &call.arguments.args[0],
                )))),
                Box::new(Expr::Call(Box::new(lower(&call.func)))),
            )
        }
        ast::Expr::Call(call) => Expr::Call(Box::new(lower(&call.func))),
        ast::Expr::Await(awaited) => lower(&awaited.value),
        ast::Expr::Named(named) => lower(&named.value),
        // a starred member is each of what it unpacks, so the tuple's length isn't known
        ast::Expr::Tuple(tuple) => Expr::Tuple(
            tuple
                .elts
                .iter()
                .map(|member| match member {
                    ast::Expr::Starred(starred) => Expr::Each(Box::new(lower(&starred.value))),
                    member => lower(member),
                })
                .collect(),
        ),
        // `a if test else None`: a None that's used as an `a` is a type checker's to catch
        ast::Expr::If(ternary) => Expr::Any(
            [ternary.body.as_ref(), ternary.orelse.as_ref()]
                .into_iter()
                .filter(|value| !value.is_none_literal_expr())
                .map(lower)
                .collect(),
        ),
        expression => match builtin(expression) {
            Some(class) => Expr::Builtin(class.into(), Box::new(Expr::Unknown)),
            None => Expr::Unknown,
        },
    }
}

/// the builtin class a literal is an instance of: `"text"`, `[]`, `{}`, `3`
fn builtin(expression: &ast::Expr) -> Option<&'static str> {
    Some(match expression {
        ast::Expr::StringLiteral(_) | ast::Expr::FString(_) => "str",
        ast::Expr::BytesLiteral(_) => "bytes",
        ast::Expr::List(_) | ast::Expr::ListComp(_) => "list",
        ast::Expr::Dict(_) | ast::Expr::DictComp(_) => "dict",
        ast::Expr::Set(_) | ast::Expr::SetComp(_) => "set",
        ast::Expr::NumberLiteral(number) => match number.value {
            Number::Int(_) => "int",
            Number::Float(_) => "float",
            Number::Complex { .. } => "complex",
        },
        // `"a" + b` and `"%s" % b` are text
        ast::Expr::BinOp(binary)
            if matches!(binary.op, Operator::Add | Operator::Mod)
                && builtin(&binary.left).is_some_and(|class| matches!(class, "str" | "bytes")) =>
        {
            builtin(&binary.left)?
        }
        _ => return None,
    })
}

/// the members of a union written with `|`, in order
fn union<'a>(expression: &'a ast::Expr, members: &mut Vec<&'a ast::Expr>) {
    match expression {
        ast::Expr::BinOp(binary) if binary.op == Operator::BitOr => {
            union(&binary.left, members);
            union(&binary.right, members);
        }
        member => members.push(member),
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

        // X | None is X. X | Y is X, but to `demonic`, which takes it to be either
        ast::Expr::BinOp(binary) if binary.op == Operator::BitOr => {
            let mut members = Vec::new();
            union(expression, &mut members);
            let members: Vec<Expr> = members
                .into_iter()
                .map(annotation)
                .filter(|member| *member != Expr::Unknown)
                .collect();

            // what the other levels take it to be: the first they make anything of
            let before = members
                .iter()
                .find(|member| {
                    !matches!(member, Expr::Demonic(_, before) if **before == Expr::Unknown)
                })
                .cloned()
                .unwrap_or(Expr::Unknown);

            match members.len() {
                0 | 1 => members.into_iter().next().unwrap_or(Expr::Unknown),
                _ => Expr::Either(members, Box::new(before)),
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
                outer @ ("list" | "List" | "set" | "Set" | "frozenset" | "FrozenSet" | "deque"
                | "Deque" | "Sequence" | "MutableSequence" | "AbstractSet" | "MutableSet"
                | "Collection" | "Iterable" | "Iterator" | "Generator" | "Reversible"
                | "AsyncIterable" | "AsyncIterator" | "AsyncGenerator"),
            ) => {
                let each = match subscript.slice.as_ref() {
                    ast::Expr::Tuple(tuple) => tuple.elts.first(),
                    each => Some(each),
                };
                let many = match each.map(annotation) {
                    // `list[tuple[Path, str]]`, which only `demonic` makes anything of
                    Some(each) if each.unknown() => Expr::Demonic(
                        Box::new(Expr::Many(Box::new(each))),
                        Box::new(Expr::Unknown),
                    ),
                    None => Expr::Unknown,
                    Some(each) => Expr::Many(Box::new(each)),
                };
                match outer {
                    "list" | "List" => Expr::Builtin("list".into(), Box::new(many)),
                    "set" | "Set" => Expr::Builtin("set".into(), Box::new(many)),
                    "frozenset" | "FrozenSet" => Expr::Builtin("frozenset".into(), Box::new(many)),
                    _ => many,
                }
            }
            Some("tuple" | "Tuple") => match subscript.slice.as_ref() {
                ast::Expr::Tuple(tuple)
                    if tuple.elts.len() == 2 && tuple.elts[1].is_ellipsis_literal_expr() =>
                {
                    match annotation(&tuple.elts[0]) {
                        each if each.unknown() => Expr::Builtin(
                            "tuple".into(),
                            Box::new(Expr::Demonic(
                                Box::new(Expr::Many(Box::new(each))),
                                Box::new(Expr::Unknown),
                            )),
                        ),
                        each => Expr::Builtin("tuple".into(), Box::new(Expr::Many(Box::new(each)))),
                    }
                }
                ast::Expr::Tuple(tuple) => Expr::Builtin(
                    "tuple".into(),
                    Box::new(Expr::Members(tuple.elts.iter().map(annotation).collect())),
                ),
                _ => Expr::Builtin("tuple".into(), Box::new(Expr::Unknown)),
            },
            // what its keys and values are, for going over it. what it is, for its own methods,
            // is the class written, `Dict[K, V]` or `Mapping[K, V]`, or a builtin dict
            Some(
                outer @ ("dict" | "Dict" | "defaultdict" | "DefaultDict" | "OrderedDict"
                | "Mapping" | "MutableMapping"),
            ) => {
                let class = match generic(&subscript.value) {
                    true => lower(&subscript.value),
                    false => Expr::Unknown,
                };
                let mapping = match subscript.slice.as_ref() {
                    ast::Expr::Tuple(pair) if pair.elts.len() == 2 => Expr::Mapping(
                        Box::new(annotation(&pair.elts[0])),
                        Box::new(annotation(&pair.elts[1])),
                        Box::new(class),
                    ),
                    _ => class,
                };
                match outer {
                    "Mapping" | "MutableMapping" => mapping,
                    _ => Expr::Builtin("dict".into(), Box::new(mapping)),
                }
            }
            Some("Annotated") => match subscript.slice.as_ref() {
                ast::Expr::Tuple(tuple) => tuple.elts.first().map_or(Expr::Unknown, annotation),
                _ => Expr::Unknown,
            },
            _ if generic(&subscript.value) => lower(&subscript.value),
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
        newest: None,
        checked: Vec::new(),
        guarded: Vec::new(),
        constants: !(arguments.args.is_empty() && arguments.keywords.is_empty())
            && arguments.args.iter().all(constant)
            && arguments
                .keywords
                .iter()
                .all(|keyword| keyword.arg.is_some() && constant(&keyword.value)),
        ascii: None,
    }
}

/// what made the bytes a `.decode()` is of, when that's all they are and the codec reads
/// ASCII as itself: the encoder in `b64encode(data).rstrip(b"=")[:8].decode("ascii")`, given
/// nothing that changes its alphabet. stripping and slicing keep a part of what was there,
/// and a replace puts in only what it's given
fn ascii_encoder(call: &ast::ExprCall) -> Option<Expr> {
    const CODECS: &[&str] = &[
        "ascii",
        "us_ascii",
        "utf_8",
        "utf8",
        "u8",
        "utf",
        "latin_1",
        "latin1",
        "latin",
        "l1",
        "iso_8859_1",
        "iso8859_1",
    ];
    let plain = |arguments: &ast::Arguments, most: usize, keywords: &[&str]| {
        arguments.args.len() <= most
            && !arguments.args.iter().any(ast::Expr::is_starred_expr)
            && arguments.keywords.iter().all(|keyword| {
                keyword
                    .arg
                    .as_ref()
                    .is_some_and(|name| keywords.contains(&name.as_str()))
            })
    };
    let ascii = |expression: &ast::Expr| matches!(expression, ast::Expr::BytesLiteral(bytes) if bytes.value.bytes().all(|byte| byte.is_ascii()));

    let ast::Expr::Attribute(decode) = call.func.as_ref() else {
        return None;
    };
    if decode.attr.id.as_str() != "decode" || !plain(&call.arguments, 2, &["encoding", "errors"]) {
        return None;
    }
    let codec = call.arguments.args.first().or_else(|| {
        call.arguments
            .keywords
            .iter()
            .find(|keyword| {
                keyword
                    .arg
                    .as_ref()
                    .is_some_and(|name| name.as_str() == "encoding")
            })
            .map(|keyword| &keyword.value)
    });
    match codec {
        None => {}
        Some(ast::Expr::StringLiteral(name)) => {
            let name = name.value.to_str().to_lowercase().replace(['-', ' '], "_");
            if !CODECS.contains(&name.as_str()) {
                return None;
            }
        }
        Some(_) => return None,
    }

    let mut value = decode.value.as_ref();
    loop {
        value = match value {
            ast::Expr::Subscript(subscript) if subscript.slice.is_slice_expr() => &subscript.value,
            ast::Expr::Call(inner) => match inner.func.as_ref() {
                ast::Expr::Attribute(method)
                    if matches!(method.attr.id.as_str(), "strip" | "lstrip" | "rstrip")
                        && plain(&inner.arguments, 1, &[]) =>
                {
                    &method.value
                }
                ast::Expr::Attribute(method)
                    if method.attr.id.as_str() == "replace"
                        && plain(&inner.arguments, 3, &["count"])
                        && inner.arguments.args.get(1).is_some_and(ascii) =>
                {
                    &method.value
                }
                _ => break,
            },
            _ => return None,
        };
    }

    let ast::Expr::Call(encoder) = value else {
        return None;
    };
    let callee = lower(&encoder.func);
    // b85encode and z85encode take pad second, where the others take their alphabet
    let most = match callee.last() {
        Some("b85encode" | "z85encode") => 2,
        _ => 1,
    };
    // and none of `altchars`, `sep` or `alphabet`, which can be anything
    let keywords = ["padded", "wrapcol", "pad", "foldspaces", "adobe", "newline"];
    plain(&encoder.arguments, most, &keywords).then_some(callee)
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

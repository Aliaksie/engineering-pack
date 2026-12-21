//! Java syntax relationships only. Method names are not resolved call targets: a method
//! declaration's target is its parameter types as written and a call's target its receiver and
//! argument shapes, which the engine joins with typed variables, packages and imports.
use crate::providers::syntax::{Language, Vocabulary, collapsed};
use craft_engine::Extraction;
use tree_sitter::Node;

pub const PROVIDER: &str = "java-tree-sitter-0.23.5/v6";

pub const LANGUAGE: Language = Language {
    name: "java",
    provider: PROVIDER,
    extensions: &["java"],
    grammar: || tree_sitter_java::LANGUAGE.into(),
    query: || include_str!("../../queries/java.scm").into(),
    vocabulary: Vocabulary::Craft,
    kinds: &[
        "java:declares-constructor",
        "java:declares-method",
        "java:declares-package",
        "java:anonymous-type",
        "java:declares-type",
        "java:extends",
        "java:implements",
        "java:imports",
        "java:imports-static",
        "java:invokes-syntax",
        "java:references-syntax",
        "java:scope",
        "java:types-field",
        "java:types-lambda",
        "java:types-local",
        "java:types-parameter",
    ],
    import: Some(import),
    detail: Some(detail),
};

/// `import a.b.C;` imports `a.b.C`; `import a.b.*;` imports `a.b.*`.
fn import(node: Node, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    let target = node
        .named_children(&mut cursor)
        .find(|n| matches!(n.kind(), "identifier" | "scoped_identifier"))?;
    let mut target = source[target.byte_range()].to_string();
    if node
        .named_children(&mut cursor)
        .any(|n| n.kind() == "asterisk")
    {
        target.push_str(".*");
    }
    Some(target)
}

/// A method or constructor declaration's parameter types as written, `(String,int)`, then
/// `private` and `static` when it is either, which no subtype overrides; a call's
/// shape `receiver.name(String,?)`, or `name(...)` without a receiver. A receiver that is not
/// a plain name, `this`, `super` or a dotted chain of them is `?`, as is an argument whose
/// type its syntax does not state. A type declaration's target is its kind.
fn detail(kind: &str, node: Node, source: &str) -> Option<String> {
    match kind {
        "java:declares-method" | "java:declares-constructor" => {
            let parameters = node.child_by_field_name("parameters")?;
            let mut cursor = parameters.walk();
            let types: Vec<String> = parameters
                .named_children(&mut cursor)
                .filter_map(|parameter| match parameter.kind() {
                    "formal_parameter" => {
                        let written =
                            collapsed(&source[parameter.child_by_field_name("type")?.byte_range()]);
                        // `String names[]` is an array of String.
                        let extra = parameter
                            .child_by_field_name("dimensions")
                            .map(|d| collapsed(&source[d.byte_range()]))
                            .unwrap_or_default();
                        Some(format!("{written}{extra}"))
                    }
                    "spread_parameter" => {
                        let mut inner = parameter.walk();
                        let written = parameter
                            .named_children(&mut inner)
                            .find(|n| !matches!(n.kind(), "modifiers" | "variable_declarator"))?;
                        Some(format!("{}...", collapsed(&source[written.byte_range()])))
                    }
                    _ => None,
                })
                .collect();
            let mut written = format!("({})", types.join(","));
            if kind == "java:declares-method" {
                let mut cursor = node.walk();
                if let Some(modifiers) =
                    node.children(&mut cursor).find(|n| n.kind() == "modifiers")
                {
                    let mut inner = modifiers.walk();
                    for modifier in modifiers.children(&mut inner) {
                        if matches!(modifier.kind(), "private" | "static") {
                            written.push(' ');
                            written.push_str(modifier.kind());
                        }
                    }
                }
            }
            Some(written)
        }
        // A type declaration's kind: class, interface, enum, record or annotation.
        "java:declares-type" => node
            .kind()
            .strip_suffix("_declaration")
            .map(|kind| kind.strip_suffix("_type").unwrap_or(kind).to_string()),
        "java:anonymous-type" => node
            .child_by_field_name("type")
            .map(|written| collapsed(&source[written.byte_range()])),
        "java:invokes-syntax" => {
            let name = &source[node.child_by_field_name("name")?.byte_range()];
            let receiver = node.child_by_field_name("object").map(|object| {
                let text = collapsed(&source[object.byte_range()]);
                let plain = text.split('.').all(|part| {
                    part.chars()
                        .next()
                        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
                        && part
                            .chars()
                            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
                });
                if plain { text } else { "?".to_string() }
            });
            let arguments = node.child_by_field_name("arguments")?;
            let mut cursor = arguments.walk();
            let shapes: Vec<String> = arguments
                .named_children(&mut cursor)
                .filter(|n| !n.is_extra())
                .map(|argument| shape(argument, source))
                .collect();
            Some(match receiver {
                Some(receiver) => format!("{receiver}.{name}({})", shapes.join(",")),
                None => format!("{name}({})", shapes.join(",")),
            })
        }
        _ => None,
    }
}

fn has_child(node: Node, kind: &str) -> bool {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).any(|n| n.kind() == kind)
}

/// The type an argument's own syntax states: a literal, `new T(...)` or a cast; `?` otherwise.
fn shape(argument: Node, source: &str) -> String {
    let text = &source[argument.byte_range()];
    let stated = match argument.kind() {
        "string_literal" | "text_block" => "String".to_string(),
        "character_literal" => "char".into(),
        "true" | "false" => "boolean".into(),
        "null_literal" => "null".into(),
        "decimal_integer_literal"
        | "hex_integer_literal"
        | "octal_integer_literal"
        | "binary_integer_literal" => if text.ends_with(['l', 'L']) {
            "long"
        } else {
            "int"
        }
        .into(),
        "decimal_floating_point_literal" | "hex_floating_point_literal" => {
            if text.ends_with(['f', 'F']) {
                "float"
            } else {
                "double"
            }
            .into()
        }
        "object_creation_expression" => match argument.child_by_field_name("type") {
            // An anonymous class body makes the argument a new, unnamed type.
            Some(written) if !has_child(argument, "class_body") => {
                collapsed(&source[written.byte_range()])
            }
            _ => "?".into(),
        },
        "cast_expression" => argument
            .child_by_field_name("type")
            .map_or("?".into(), |written| {
                collapsed(&source[written.byte_range()])
            }),
        _ => "?".into(),
    };
    // A shape is one token of the call's target: a type spelled with `(`, `)` or `,` inside
    // its generic arguments is not stated.
    if stated.contains(['(', ')']) || stated.contains(',') {
        "?".into()
    } else {
        stated
    }
}

pub fn extract(path: &str, bytes: &[u8]) -> Result<Extraction, String> {
    LANGUAGE.extract(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each fact's kind, name, target and cited text, in source order.
    fn facts(source: &str, kinds: &[&str]) -> Vec<(String, String, String, String)> {
        let result = extract("S.java", source.as_bytes()).unwrap();
        assert!(!result.partial);
        result
            .evidence
            .iter()
            .filter(|e| kinds.contains(&e.kind.as_str()))
            .map(|e| {
                (
                    e.kind.clone(),
                    e.name.clone(),
                    e.target.clone().unwrap_or_default(),
                    source[e.start_byte..e.end_byte].to_string(),
                )
            })
            .collect()
    }

    #[test]
    fn a_method_records_whether_it_is_private_or_static() {
        let source = "class A {\n  @Override\n  public String a(int x) { return \"\"; }\n  private static void b(String... s) {}\n  static int c() { return 0; }\n  private A() {}\n}\n";
        let targets: Vec<String> = facts(
            source,
            &["java:declares-method", "java:declares-constructor"],
        )
        .into_iter()
        .map(|(_, name, target, _)| format!("{name} {target}"))
        .collect();
        assert_eq!(
            targets,
            [
                "a (int)",
                "b (String...) private static",
                "c () static",
                "A ()"
            ]
        );
    }

    #[test]
    fn a_type_declaration_records_its_kind() {
        let source =
            "class A {}\ninterface B {}\nenum C { X }\nrecord D(int n) {}\n@interface E {}\n";
        let found: Vec<String> = facts(source, &["java:declares-type"])
            .into_iter()
            .map(|(_, name, target, _)| format!("{name} {target}"))
            .collect();
        assert_eq!(
            found,
            [
                "A class",
                "B interface",
                "C enum",
                "D record",
                "E annotation"
            ]
        );
    }

    #[test]
    fn packages_typed_variables_and_supertypes_cite_their_tokens() {
        let source = "package shop.core;\nimport other.Store;\nclass FileStore extends Base<Item> implements Store, shop.Audit {\n  private final Store backup, mirror;\n  FileStore(Store primary) { Store local = primary; var guessed = primary; }\n}\ninterface Repo extends JpaRepository<Order, Long> {}\n";
        let kinds = [
            "java:declares-package",
            "java:types-field",
            "java:types-parameter",
            "java:types-local",
            "java:implements",
            "java:extends",
        ];
        let found: Vec<_> = facts(source, &kinds)
            .into_iter()
            .map(|(kind, name, target, cited)| {
                format!("{kind} {name} {target} [{}]", cited.lines().next().unwrap())
            })
            .collect();
        assert_eq!(
            found,
            [
                "java:declares-package shop.core  [package shop.core;]",
                "java:extends Base Base<Item> [Base<Item>]",
                "java:implements Store Store [Store]",
                "java:implements Audit shop.Audit [shop.Audit]",
                "java:types-field backup Store [backup]",
                "java:types-field mirror Store [mirror]",
                "java:types-parameter primary Store [primary]",
                "java:types-local local Store [local]",
                "java:types-local guessed var [guessed]",
                "java:extends JpaRepository JpaRepository<Order,Long> [JpaRepository<Order, Long>]",
            ]
        );
        let result = extract("S.java", source.as_bytes()).unwrap();
        let owner = |name: &str| {
            let variable = result.evidence.iter().find(|e| e.name == name).unwrap();
            variable.container.as_ref().map(|id| {
                let owner = result.evidence.iter().find(|e| &e.id == id).unwrap();
                owner.name.clone()
            })
        };
        assert_eq!(owner("backup"), None);
        assert_eq!(owner("primary").as_deref(), Some("FileStore"));
        assert_eq!(owner("local").as_deref(), Some("FileStore"));
    }

    #[test]
    fn loop_resource_catch_and_lambda_variables_are_cited() {
        let source = "class A { void f(java.util.List<Store> all) {\n for (Store s : all) {}\n try (Store r = open()) {} catch (IOException | Error e) {}\n all.forEach(x -> x.save());\n all.forEach((y, z) -> {});\n} }";
        let found: Vec<_> = facts(source, &["java:types-local", "java:types-lambda"])
            .into_iter()
            .map(|(kind, name, target, _)| format!("{kind} {name} {target}"))
            .collect();
        assert_eq!(
            found,
            [
                "java:types-local s Store",
                "java:types-local r Store",
                "java:types-local e IOException|Error",
                "java:types-lambda x x",
                "java:types-lambda y y",
                "java:types-lambda z z",
            ]
        );
    }

    #[test]
    fn anonymous_classes_span_their_body_and_name_their_supertype() {
        let source =
            "class A { void f() { run(new shop.Store() { public void save(String s) {} }); } }";
        let result = extract("A.java", source.as_bytes()).unwrap();
        let anonymous = result
            .evidence
            .iter()
            .find(|e| e.kind == "java:anonymous-type")
            .unwrap();
        assert_eq!(anonymous.target.as_deref(), Some("shop.Store"));
        assert!(source[anonymous.start_byte..anonymous.end_byte].starts_with("new shop.Store()"));
        let save = result.evidence.iter().find(|e| e.name == "save").unwrap();
        assert!(anonymous.start_byte < save.start_byte && save.end_byte < anonymous.end_byte);
    }

    #[test]
    fn methods_carry_parameter_types_and_calls_their_shape() {
        let source = "class S {\n  void save(String sku) {}\n  void save(int n, java.util.Map<String, Integer> m, String... rest) {}\n  S() {}\n  void run(Store store) {\n    store.save(\"sku\");\n    this.store.save(42, 4L, 1.5f, 'c', true, null);\n    save(new Item(), (Store) x, y, new Runnable() { public void run() {} });\n    factory().save(\"x\");\n    Store.load(\"\"\"\n  text\"\"\");\n  }\n}\n";
        let found: Vec<_> = facts(
            source,
            &[
                "java:declares-method",
                "java:declares-constructor",
                "java:invokes-syntax",
            ],
        )
        .into_iter()
        .map(|(kind, name, target, _)| format!("{kind} {name} {target}"))
        .collect();
        assert_eq!(
            found,
            [
                "java:declares-method save (String)",
                "java:declares-method save (int,java.util.Map<String,Integer>,String...)",
                "java:declares-constructor S ()",
                "java:declares-method run (Store)",
                "java:invokes-syntax save store.save(String)",
                "java:invokes-syntax save this.store.save(int,long,float,char,boolean,null)",
                "java:invokes-syntax save save(Item,Store,?,?)",
                "java:declares-method run ()",
                "java:invokes-syntax save ?.save(String)",
                "java:invokes-syntax factory factory()",
                "java:invokes-syntax load Store.load(String)",
            ]
        );
    }

    #[test]
    fn chained_same_name_calls_have_distinct_name_token_citations() {
        let source = b"class A { String f(String s) { return s.trim().trim(); } }";
        let result = extract("A.java", source).unwrap();
        let calls: Vec<_> = result
            .evidence
            .iter()
            .filter(|e| e.kind == "java:invokes-syntax")
            .collect();
        assert_eq!(calls.len(), 2);
        assert_ne!(calls[0].id, calls[1].id);
        for call in calls {
            assert_eq!(&source[call.start_byte..call.end_byte], b"trim");
        }
    }

    #[test]
    fn calls_have_lexical_containers_not_resolved_callees() {
        let source = b"import example.Schema;\nimport static java.util.Collections.*;\nclass Generator {\n String type(Schema s) { return schema(s); }\n String type(String s) { return super.type(s); }\n String schema(Schema s) { return \"notACall()\"; }\n}";
        let result = extract("Generator.java", source).unwrap();
        let calls: Vec<_> = result
            .evidence
            .iter()
            .filter(|e| e.kind == "java:invokes-syntax")
            .collect();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "schema");
        assert_eq!(calls[0].target.as_deref(), Some("schema(?)"));
        assert_ne!(calls[0].container, calls[1].container);
        for call in calls {
            let owner = result
                .evidence
                .iter()
                .find(|e| Some(&e.id) == call.container.as_ref())
                .unwrap();
            assert_eq!(owner.kind, "java:declares-method");
            assert_eq!(owner.name, "type");
            assert_eq!(owner.line, call.line);
        }
        assert!(
            result
                .evidence
                .iter()
                .any(|e| e.kind == "java:imports-static"
                    && e.target.as_deref() == Some("java.util.Collections.*"))
        );
        assert!(
            extract("Bad.java", b"class Bad { void broken( }")
                .unwrap()
                .partial
        );
    }

    #[test]
    fn method_references_are_cited_apart_from_calls() {
        let source = b"class A { void f(java.util.List<String> xs) { xs.forEach(Policy::apply); xs.map(this::trim).map(String::new); } }";
        let result = extract("A.java", source).unwrap();
        let references: Vec<_> = result
            .evidence
            .iter()
            .filter(|e| e.kind == "java:references-syntax")
            .map(|e| (e.name.as_str(), &source[e.start_byte..e.end_byte]))
            .collect();
        assert_eq!(
            references,
            [("apply", &b"apply"[..]), ("trim", &b"trim"[..])]
        );
        let owner = result
            .evidence
            .iter()
            .find(|e| e.kind == "java:references-syntax")
            .and_then(|r| {
                result
                    .evidence
                    .iter()
                    .find(|e| Some(&e.id) == r.container.as_ref())
            })
            .unwrap();
        assert_eq!(owner.name, "f");
    }

    #[test]
    fn constructors_lambdas_and_anonymous_initializers_keep_distinct_containers() {
        let source = b"class A { int field = init(); A() { setup(); } void run() { Runnable r = () -> later(); Object o = new Object() { int x = init(); void nested() { inner(); } }; } }";
        let result = extract("A.java", source).unwrap();
        let owners: Vec<_> = result
            .evidence
            .iter()
            .filter(|e| e.kind == "java:invokes-syntax")
            .map(|call| {
                (
                    call.name.as_str(),
                    result
                        .evidence
                        .iter()
                        .find(|e| Some(&e.id) == call.container.as_ref())
                        .map(|e| e.name.as_str()),
                )
            })
            .collect();
        assert_eq!(
            owners,
            vec![
                ("init", None),
                ("setup", Some("A")),
                ("later", Some("run")),
                ("init", None),
                ("inner", Some("nested"))
            ]
        );
    }
}

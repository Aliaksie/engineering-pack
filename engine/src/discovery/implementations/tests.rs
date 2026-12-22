use super::*;

#[test]
fn a_wanted_method_names_its_type_and_optional_parameters() {
    let parsed = wanted("shop.Store.save(String, java.util.Map<String, Integer>)").unwrap();
    assert_eq!(parsed.qualifier, "shop.Store");
    assert_eq!(parsed.name, "save");
    assert_eq!(
        parsed.parameters,
        Some(vec![
            "String".into(),
            "java.util.Map<String,Integer>".into()
        ])
    );
    assert_eq!(wanted("Store#save()").unwrap().parameters, Some(vec![]));
    assert_eq!(wanted("Store::save").unwrap().parameters, None);
    for invalid in [
        "save",
        "Store.",
        ".save",
        "Store.save(",
        "a..b.save",
        "Store.9x",
    ] {
        assert!(wanted(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn types_compare_erased_and_unqualified() {
    assert_eq!(erased("java.util.List<Map<String, X>>"), "List");
    assert_eq!(erased("String..."), "String...");
    assert_eq!(erased("shop.Item[]"), "Item[]");
    assert_eq!(erased("int"), "int");
}

#[test]
fn arguments_pass_by_stated_type_widening_and_boxing() {
    assert!(pass("String", "String") == Pass::Exact);
    assert!(pass("String", "int") == Pass::No);
    assert!(pass("int", "String") == Pass::No);
    assert!(pass("int", "long") == Pass::Converts);
    assert!(pass("long", "int") == Pass::No);
    assert!(pass("int", "Integer") == Pass::Converts);
    assert!(pass("Integer", "long") == Pass::Converts);
    assert!(pass("null", "int") == Pass::No);
    assert!(pass("null", "Store") == Pass::Converts);
    assert!(pass("?", "int") == Pass::Unknown);
    assert!(pass("Item", "Sku") == Pass::Unknown);
    assert!(pass("String", "CharSequence") == Pass::Converts);
}

fn fact(
    path: &str,
    id: &str,
    kind: &str,
    name: &str,
    target: Option<&str>,
    span: (usize, usize),
    container: Option<&str>,
) -> Fact {
    Fact {
        path: path.into(),
        evidence: Evidence {
            id: id.into(),
            kind: kind.into(),
            name: name.into(),
            line: 1,
            column: span.0 + 1,
            start_byte: span.0,
            end_byte: span.1,
            target: target.map(str::to_string),
            container: container.map(str::to_string),
        },
    }
}

/// `package shop; interface Store { void save(String s); void save(int n); }` and a caller in
/// `app` that imports it, holds it in a field and calls both overloads and an untyped one.
pub(super) fn index() -> Index {
    let store = vec![
        fact(
            "shop/Store.java",
            "p1",
            "java:declares-package",
            "shop",
            None,
            (0, 13),
            None,
        ),
        fact(
            "shop/Store.java",
            "t1",
            "java:declares-type",
            "Store",
            None,
            (14, 100),
            None,
        ),
        fact(
            "shop/Store.java",
            "m1",
            "java:declares-method",
            "save",
            Some("(String)"),
            (30, 50),
            None,
        ),
        fact(
            "shop/Store.java",
            "m2",
            "java:declares-method",
            "save",
            Some("(int)"),
            (60, 80),
            None,
        ),
    ];
    let file = vec![
        fact(
            "shop/File.java",
            "p2",
            "java:declares-package",
            "shop",
            None,
            (0, 13),
            None,
        ),
        fact(
            "shop/File.java",
            "t2",
            "java:declares-type",
            "File",
            None,
            (14, 200),
            None,
        ),
        fact(
            "shop/File.java",
            "i2",
            "java:implements",
            "Store",
            Some("Store"),
            (40, 45),
            None,
        ),
        fact(
            "shop/File.java",
            "m3",
            "java:declares-method",
            "save",
            Some("(int)"),
            (60, 90),
            None,
        ),
        fact(
            "shop/File.java",
            "m4",
            "java:declares-method",
            "save",
            Some("(String)"),
            (100, 130),
            None,
        ),
    ];
    let caller = vec![
        fact(
            "app/Use.java",
            "p3",
            "java:declares-package",
            "app",
            None,
            (0, 12),
            None,
        ),
        fact(
            "app/Use.java",
            "imp",
            "java:imports",
            "shop.Store",
            Some("shop.Store"),
            (13, 31),
            None,
        ),
        fact(
            "app/Use.java",
            "t3",
            "java:declares-type",
            "Use",
            None,
            (32, 400),
            None,
        ),
        fact(
            "app/Use.java",
            "f1",
            "java:types-field",
            "store",
            Some("Store"),
            (50, 55),
            None,
        ),
        fact(
            "app/Use.java",
            "run",
            "java:declares-method",
            "run",
            Some("(Object)"),
            (60, 390),
            None,
        ),
        fact(
            "app/Use.java",
            "o",
            "java:types-parameter",
            "o",
            Some("Object"),
            (70, 71),
            Some("run"),
        ),
        fact(
            "app/Use.java",
            "c1",
            "java:invokes-syntax",
            "save",
            Some("store.save(String)"),
            (100, 104),
            Some("run"),
        ),
        fact(
            "app/Use.java",
            "c2",
            "java:invokes-syntax",
            "save",
            Some("store.save(int)"),
            (150, 154),
            Some("run"),
        ),
        fact(
            "app/Use.java",
            "c3",
            "java:invokes-syntax",
            "save",
            Some("store.save(?)"),
            (200, 204),
            Some("run"),
        ),
        fact(
            "app/Use.java",
            "c4",
            "java:invokes-syntax",
            "save",
            Some("other.save(String)"),
            (250, 254),
            Some("run"),
        ),
        fact(
            "app/Use.java",
            "c5",
            "java:invokes-syntax",
            "save",
            Some("o.save(String)"),
            (300, 304),
            Some("run"),
        ),
    ];
    let all: Vec<Fact> = store.into_iter().chain(file).chain(caller).collect();
    let globals = all
        .iter()
        .filter(|f| GLOBAL_KINDS.contains(&f.evidence.kind.as_str()))
        .cloned()
        .collect();
    Index::new(globals, all)
}

#[test]
fn a_qualified_method_resolves_its_callers_overloads_and_implementation() {
    let index = index();
    let report = report(
        &index,
        &Entry::Method(wanted("shop.Store.save(String)").unwrap()),
    );
    assert_eq!(report["status"], "resolved", "{report:#}");
    assert_eq!(report["method"]["declaration"]["id"], "m1");
    let statuses: Vec<(String, String)> = report["callers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["call"]["id"].as_str().unwrap().into(),
                s["status"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert_eq!(
        statuses,
        [
            ("c1".into(), "resolved".into()),
            ("c3".into(), "ambiguous".into()),
            ("c4".into(), "unresolved".into()),
        ]
    );
    // `o` is an Object, declared outside the sources: another receiver, not this method.
    assert_eq!(report["otherReceivers"]["java.lang.Object"], 1);
    assert_eq!(report["implementations"][0]["type"], "shop.File");
    assert_eq!(report["implementations"][0]["method"]["id"], "m4");
    assert_eq!(report["implementations"].as_array().unwrap().len(), 1);
    // Without parameter types the two overloads are alternatives.
    let both = super::report(&index, &Entry::Method(wanted("Store.save").unwrap()));
    assert_eq!(both["status"], "ambiguous");
    assert_eq!(both["alternatives"].as_array().unwrap().len(), 2);
}

#[test]
fn a_call_site_resolves_to_the_same_declared_method() {
    let index = index();
    let from_call = report(
        &index,
        &Entry::Call {
            path: "app/Use.java".into(),
            line: 1,
            column: Some(101),
        },
    );
    assert_eq!(from_call["status"], "resolved", "{from_call:#}");
    assert_eq!(from_call["method"]["declaration"]["id"], "m1");
    assert_eq!(from_call["entry"]["receiver"]["via"], "field");
    assert_eq!(from_call["entry"]["receiver"]["declaration"]["id"], "f1");
}

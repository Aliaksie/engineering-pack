//! `craft locate --implementations` over the graded Java callers fixture: a qualified method
//! and a call on a constructor-injected field resolve the same declared method, the call sites
//! and direct implementations are exact, and every outcome that cannot be resolved stays
//! ambiguous or unresolved with its reason instead of a name match.
mod support;
use serde_json::Value;
use std::fs;
use std::path::Path;
use support::Repo;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../evals/tasks/pi-callers-lookup/environment/repo"
);
const SHOP: &str = "src/main/java/com/acme/shop";

fn files(dir: &Path, base: &Path, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, base, out);
        } else {
            let relative = path.strip_prefix(base).unwrap().to_str().unwrap();
            out.push((
                relative.replace('\\', "/"),
                fs::read_to_string(&path).unwrap(),
            ));
        }
    }
}

fn fixture() -> Repo {
    let mut found = Vec::new();
    files(Path::new(FIXTURE), Path::new(FIXTURE), &mut found);
    let borrowed: Vec<(&str, &str)> = found
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    Repo::new("java-implementations", &borrowed)
}

fn implementations(repo: &Repo, value: &str) -> Value {
    let argv: Vec<String> = ["locate", "--root", repo.path(), "--implementations", value]
        .into_iter()
        .map(str::to_string)
        .collect();
    // The first lookup indexes the fixture; it is small enough for one refresh.
    let outcome = craft_application::cli::run_structured(&argv);
    assert_eq!(outcome.exit_code, 0, "{}", outcome.stderr);
    let result: Value = serde_json::from_str(&outcome.stdout).unwrap();
    assert_eq!(result["coverage"]["complete"], true, "{result:#}");
    result
}

/// `path:line status` of every reported caller.
fn callers(result: &Value) -> Vec<String> {
    result["callers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|site| {
            format!(
                "{}:{} {}",
                site["call"]["path"].as_str().unwrap(),
                site["call"]["line"],
                site["status"].as_str().unwrap()
            )
        })
        .collect()
}

fn types(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|item| item["type"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_qualified_method_and_a_call_on_an_injected_field_resolve_the_same_declaration() {
    let repo = fixture();
    let qualified = implementations(&repo, "com.acme.shop.Store.save(String)");
    assert_eq!(qualified["status"], "resolved", "{qualified:#}");
    let declaration = &qualified["method"]["declaration"];
    assert_eq!(declaration["path"], format!("{SHOP}/Store.java"));
    assert_eq!(declaration["line"], 4);
    assert_eq!(declaration["excerpt"], "void save(String sku);");
    assert_eq!(qualified["method"]["signature"], "save(String)");

    let restock = format!("{SHOP}/Restock.java");
    let controller = "src/main/java/com/acme/web/StoreController.java";
    assert_eq!(
        callers(&qualified),
        [
            format!("{SHOP}/Handler.java:11 resolved"),
            format!("{restock}:18 resolved"),
            format!("{restock}:20 ambiguous"),
            format!("{restock}:25 unresolved"),
            format!("{restock}:26 unresolved"),
            format!("{controller}:13 resolved"),
        ]
    );
    let sites = &qualified["callers"].as_array().unwrap()[1..];
    // The field the call goes through, and the constructor that injects it, are cited.
    assert_eq!(sites[0]["receiver"]["via"], "field");
    assert_eq!(sites[0]["receiver"]["declaration"]["line"], 4);
    assert_eq!(sites[0]["call"]["excerpt"], "store.save(\"sku\");");
    // `save(sku)`: sku's type is not stated by the call, so both overloads stay.
    assert_eq!(sites[1]["alternatives"].as_array().unwrap().len(), 2);
    assert!(sites[2]["reason"].as_str().unwrap().contains("backup"));
    assert!(sites[3]["reason"].as_str().unwrap().contains("expression"));
    // Same name on other receivers is counted, never bound: the int overload, the archive's
    // Store, the unrelated Cart.
    let other = &qualified["otherReceivers"];
    assert_eq!(other["com.acme.shop.Cart"], 1);
    assert_eq!(other["com.acme.archive.Store"], 2);
    assert_eq!(other["com.acme.shop.Store"], 2, "{other:#}");

    // Both direct implementations, whichever bean annotations say is active.
    assert_eq!(
        types(&qualified["implementations"]),
        ["com.acme.shop.FileStore", "com.acme.shop.MemoryStore"]
    );
    assert_eq!(
        qualified["dispatch"],
        "possible, by declared types only; not an observed execution"
    );
    for found in qualified["implementations"].as_array().unwrap() {
        assert_eq!(found["relation"], "implements");
        assert!(
            found["clause"]["excerpt"]
                .as_str()
                .unwrap()
                .contains("implements Store")
        );
        // A declaration's span starts at its annotations and covers its body.
        let path = repo.root.join(found["method"]["path"].as_str().unwrap());
        let bytes = fs::read(path).unwrap();
        let span = &bytes[found["method"]["startByte"].as_u64().unwrap() as usize
            ..found["method"]["endByte"].as_u64().unwrap() as usize];
        let span = String::from_utf8_lossy(span);
        assert!(span.starts_with("@Override"), "{span}");
        assert!(span.contains("public void save(String sku) {"), "{span}");
    }

    let from_call = implementations(&repo, &format!("{controller}:13"));
    assert_eq!(from_call["status"], "resolved", "{from_call:#}");
    assert_eq!(
        from_call["method"]["declaration"],
        qualified["method"]["declaration"]
    );
    assert_eq!(from_call["entry"]["receiver"]["via"], "field");
    assert_eq!(from_call["entry"]["receiver"]["declaration"]["line"], 6);
    assert_eq!(from_call["implementations"], qualified["implementations"]);

    // From a parameter: the int overload, with the same two implementations of it.
    let parameter = implementations(&repo, &format!("{controller}:14"));
    assert_eq!(parameter["method"]["signature"], "save(int)");
    assert_eq!(parameter["entry"]["receiver"]["via"], "parameter");
    assert_eq!(
        types(&parameter["implementations"]),
        ["com.acme.shop.FileStore", "com.acme.shop.MemoryStore"]
    );
}

#[test]
fn ambiguous_unresolved_and_zero_implementation_outcomes_are_distinct() {
    let repo = fixture();
    // Two packages declare Store.
    let unqualified = implementations(&repo, "Store.save(String)");
    assert_eq!(unqualified["status"], "ambiguous");
    assert_eq!(
        types(&unqualified["alternatives"]),
        ["com.acme.archive.Store", "com.acme.shop.Store"]
    );
    // The archive's Store: its own same-package caller, no implementation.
    let archive = implementations(&repo, "com.acme.archive.Store.save");
    assert_eq!(archive["status"], "resolved");
    assert_eq!(
        callers(&archive),
        [
            "src/main/java/com/acme/archive/Archiver.java:11 resolved".to_string(),
            format!("{SHOP}/Restock.java:23 resolved"),
            // A receiver with no declaration could be either Store: kept, not bound.
            format!("{SHOP}/Restock.java:25 unresolved"),
            format!("{SHOP}/Restock.java:26 unresolved"),
        ]
    );
    assert_eq!(archive["implementations"].as_array().unwrap().len(), 0);
    assert_eq!(archive["dispatch"], "zero known implementations");
    // One implementation.
    let ledger = implementations(&repo, "com.acme.shop.Ledger.record(String)");
    assert_eq!(
        types(&ledger["implementations"]),
        ["com.acme.shop.AuditLedger"]
    );
    // A Spring Data repository: declared, called, never given a generated implementation.
    let orders = implementations(&repo, "com.acme.shop.OrderRepository.findBySku");
    assert_eq!(orders["status"], "resolved");
    // `sku` has no stated type and JpaRepository may declare another overload: the site is
    // kept as ambiguous, with the declared method its only alternative.
    assert_eq!(
        callers(&orders),
        [format!("{SHOP}/Restock.java:24 ambiguous")]
    );
    assert!(
        orders["callers"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("supertype")
    );
    assert_eq!(orders["dispatch"], "zero known implementations");
    assert_eq!(
        orders["limits"][0]["supertype"],
        "JpaRepository<Order,Long>"
    );
    // Without parameter types, the two overloads are the alternatives.
    let overloads = implementations(&repo, "com.acme.shop.Store.save");
    assert_eq!(overloads["status"], "ambiguous");
    assert_eq!(overloads["alternatives"].as_array().unwrap().len(), 2);
    // A call whose receiver is an expression stays unresolved at the entry.
    let expression = implementations(&repo, &format!("{SHOP}/Restock.java:26:21"));
    assert_eq!(expression["status"], "unresolved", "{expression:#}");
    let missing = implementations(&repo, "com.acme.shop.Store.remove");
    assert_eq!(missing["status"], "not-found");
}

#[test]
fn overloads_follow_the_argument_not_the_declaration_order() {
    let repo = fixture();
    let reversed = "package com.acme.shop;\n\npublic interface Store {\n    void save(int quantity);\n\n    void save(String sku);\n}\n";
    for store in [None, Some(reversed)] {
        if let Some(text) = store {
            repo.write(&format!("{SHOP}/Store.java"), text);
        }
        let restock = format!("{SHOP}/Restock.java");
        let text = implementations(&repo, &format!("{restock}:18"));
        assert_eq!(text["method"]["signature"], "save(String)");
        let int = implementations(&repo, &format!("{restock}:19"));
        assert_eq!(int["method"]["signature"], "save(int)");
        assert_eq!(
            int["callers"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|s| s["status"] == "resolved")
                .count(),
            2,
            "{int:#}"
        );
    }
}

#[test]
fn text_output_names_the_declaration_callers_and_possible_implementations() {
    let repo = fixture();
    let argv: Vec<String> = [
        "locate",
        "--root",
        repo.path(),
        "--implementations",
        "com.acme.shop.Store.save(String)",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let outcome = craft_application::cli::run(&argv);
    assert_eq!(outcome.exit_code, 0, "{}", outcome.stderr);
    let text = outcome.stdout;
    assert!(
        text.starts_with(&format!(
            "declared: com.acme.shop.Store.save(String) at {SHOP}/Store.java:4\n"
        )),
        "{text}"
    );
    assert!(text.contains("callers: 6\n"), "{text}");
    assert!(
        text.contains(
            "implementations (possible, by declared types only; not an observed execution): 2\n"
        ),
        "{text}"
    );
    assert!(!text.contains("incomplete"), "{text}");
}

/// Cases where a name match or a narrow view would bind a call wrongly: a local outside its
/// block, an overload a supertype may declare, an anonymous class in another file, a type
/// variable and a type declared twice.
#[test]
fn scope_inheritance_anonymous_generic_and_duplicate_cases_never_bind_wrongly() {
    let repo = Repo::new(
        "java-implementations-edges",
        &[
            (
                "a/Store.java",
                "package a;\npublic interface Store { void save(String s); }\n",
            ),
            (
                "b/Store.java",
                "package b;\npublic interface Store { void save(String s); }\n",
            ),
            (
                "a/Svc.java",
                "package a;\nclass Svc {\n  Store store;\n  void f(boolean c) {\n    if (c) { b.Store store = null; store.save(\"1\"); }\n    store.save(\"2\");\n  }\n  void g(java.util.List<b.Store> all) {\n    for (b.Store store : all) {}\n    store.save(\"3\");\n    all.forEach(store -> store.save(\"4\"));\n    store.save(\"5\");\n  }\n}\n",
            ),
            (
                "c/Child.java",
                "package c;\nclass Parent { void put(String s) {} }\nclass Child extends Parent { void put(int i) {} }\nclass Use { void f(Child child, Object o) { child.put(o); child.put(3); } }\n",
            ),
            (
                "a/Anon.java",
                "package a;\nclass Anon { Object make() { return new a.Store() { public void save(String s) {} }; } }\n",
            ),
            (
                "g/Box.java",
                "package g;\ninterface Box<T> { void add(T t); }\nclass StrBox implements Box<String> { public void add(String s) {} }\nclass UseBox { void f(Box<String> box) { box.add(\"x\"); } }\n",
            ),
            (
                "d1/Dup.java",
                "package d;\npublic class Dup { void run() {} }\n",
            ),
            (
                "d2/Dup.java",
                "package d;\npublic class Dup { void run() {} }\n",
            ),
        ],
    );
    let site = |result: &Value, line: u64| -> String {
        result["callers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["call"]["path"] == "a/Svc.java" && s["call"]["line"] == line)
            .map_or("absent".into(), |s| {
                s["status"].as_str().unwrap().to_string()
            })
    };
    // A local is visible only in the block, loop or lambda that declares it.
    let field = implementations(&repo, "a.Store.save(String)");
    let local = implementations(&repo, "b.Store.save(String)");
    for (line, a, b) in [
        (5, "absent", "resolved"),
        (6, "resolved", "absent"),
        (10, "resolved", "absent"),
        (11, "unresolved", "unresolved"),
        (12, "resolved", "absent"),
    ] {
        assert_eq!((line, site(&field, line).as_str()), (line, a), "{field:#}");
        assert_eq!((line, site(&local, line).as_str()), (line, b), "{local:#}");
    }
    // An anonymous class spelled with its qualified type, in another file, is an implementation.
    let relations: Vec<(String, String)> = field["implementations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["relation"].as_str().unwrap().into(),
                i["clause"]["path"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert_eq!(
        relations,
        [("anonymous".to_string(), "a/Anon.java".to_string())]
    );

    // Child extends Parent: an argument of unknown type may reach the inherited
    // Parent.put(String) as well as Child.put(int).
    let put = implementations(&repo, "c/Child.java:4:51");
    assert_eq!(put["status"], "ambiguous", "{put:#}");
    let alternatives: Vec<String> = put["alternatives"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            format!(
                "{}.{}",
                a["type"].as_str().unwrap(),
                a["signature"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(alternatives, ["c.Child.put(int)", "c.Parent.put(String)"]);
    // An exact stated match is unique: no inherited overload is more specific.
    let exact = implementations(&repo, "c/Child.java:4:65");
    assert_eq!(exact["method"]["signature"], "put(int)", "{exact:#}");

    // A type variable matches any argument, and the implementation's concrete parameter.
    let add = implementations(&repo, "g.Box.add");
    assert_eq!(add["status"], "resolved", "{add:#}");
    assert_eq!(add["callerCounts"]["resolved"], 1, "{add:#}");
    assert_eq!(types(&add["implementations"]), ["g.StrBox"]);

    let duplicate = implementations(&repo, "d.Dup.run");
    assert_eq!(duplicate["status"], "ambiguous");
    assert!(
        duplicate["reason"]
            .as_str()
            .unwrap()
            .contains("more than one source")
    );
    assert_eq!(duplicate["alternatives"].as_array().unwrap().len(), 2);
}

#[test]
fn private_and_static_methods_enum_bodies_and_field_chains_follow_java_rules() {
    let repo = Repo::new(
        "java-implementations-rules",
        &[
            (
                "p/Policy.java",
                "package p;\npublic interface Policy { long apply(long cents); }\n",
            ),
            (
                "p/Mode.java",
                "package p;\npublic enum Mode implements Policy {\n  HALF {\n    public long apply(long cents) { return cents / 2; }\n  },\n  FULL {\n    public long apply(long cents) { return cents; }\n  };\n  static final Policy DEFAULT = HALF;\n}\n",
            ),
            (
                "p/Base.java",
                "package p;\nclass Base {\n  String where() { return path(1); }\n  private String path(int depth) { return \"\"; }\n  static String util() { return \"\"; }\n}\nclass Child extends Base {\n  String where() { return \"child\"; }\n  private String path(int depth) { return \"child\"; }\n  static String util() { return \"child\"; }\n}\n",
            ),
            (
                "p/Use.java",
                "package p;\nclass Use {\n  long go() {\n    return Mode.DEFAULT.apply(10);\n  }\n}\n",
            ),
        ],
    );
    // Each constant body of an enum that implements the interface is a possible target.
    let policy = implementations(&repo, "p.Policy.apply(long)");
    let lines: Vec<u64> = policy["implementations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["method"]["line"].as_u64().unwrap())
        .collect();
    assert_eq!(lines, [4, 7], "{policy:#}");
    // A private or static method is never overridden, nor does a private one override.
    let where_ = implementations(&repo, "p.Base.where()");
    assert_eq!(types(&where_["implementations"]), ["p.Child"]);
    for fixed in ["p.Base.path(int)", "p.Base.util()"] {
        let result = implementations(&repo, fixed);
        assert_eq!(result["status"], "resolved", "{result:#}");
        assert_eq!(result["implementations"], serde_json::json!([]), "{fixed}");
        assert_eq!(
            result["dispatch"],
            "none: a private or static method is not overridden"
        );
    }
    // `Mode.DEFAULT` is a field of a source type, not a type outside the sources.
    let chain = implementations(&repo, "p/Use.java:4");
    assert_eq!(chain["entry"]["status"], "unresolved", "{chain:#}");
    assert_eq!(
        chain["entry"]["reason"],
        "a field chain's type is not followed"
    );
}

#[test]
fn methods_and_fields_inherited_from_supertypes_in_the_sources_are_followed() {
    let repo = Repo::new(
        "java-implementations-supertypes",
        &[
            (
                "h/Repo.java",
                "package h;\npublic interface Repo { void put(String k); }\n",
            ),
            (
                "h/Base.java",
                "package h;\npublic abstract class Base {\n  protected Repo repo;\n  public void save(String s) {}\n  public void save(Object o) {}\n  abstract void run();\n}\n",
            ),
            (
                "h/Mid.java",
                "package h;\npublic class Mid extends Base { void run() {} }\n",
            ),
            (
                "h/Leaf.java",
                "package h;\npublic class Leaf extends Mid {\n  void go() {\n    save(\"x\");\n    super.run();\n    repo.put(\"k\");\n  }\n}\n",
            ),
            (
                "h/Wide.java",
                "package h;\ninterface Saver { void save(String s); }\nabstract class Wide extends Mystery implements Saver {}\nenum Tag { A }\nclass Res implements java.io.Closeable { void put(Object o) {} public void close() {} }\n",
            ),
            (
                "h/Use.java",
                "package h;\nclass Use {\n  void f(Leaf leaf, Wide wide, Tag tag, Res res) {\n    leaf.save(\"a\");\n    leaf.toString();\n    wide.save(\"b\");\n    tag.name();\n    Mid m = new Mid() { void run() { save(\"z\"); } };\n    res.put(tag);\n  }\n}\n",
            ),
        ],
    );
    // A call on a subtype two levels down reaches the declaring supertype's method, in
    // another source.
    let inherited = implementations(&repo, "h/Use.java:4");
    assert_eq!(inherited["status"], "resolved", "{inherited:#}");
    assert_eq!(inherited["method"]["type"], "h.Base");
    assert_eq!(inherited["method"]["signature"], "save(String)");
    assert_eq!(inherited["entry"]["method"]["inherited"], true);
    // The qualified name of the subtype names the same declaration.
    let qualified = implementations(&repo, "h.Leaf.save(String)");
    assert_eq!(qualified["method"]["type"], "h.Base", "{qualified:#}");
    assert_eq!(
        qualified["method"]["declaration"]["id"],
        inherited["method"]["declaration"]["id"]
    );
    // Its callers: through the subtype, implicitly in a subclass and inside an anonymous
    // subclass. A call on a type whose hierarchy does not include Base is another receiver.
    assert_eq!(
        callers(&qualified),
        [
            "h/Leaf.java:4 resolved",
            "h/Use.java:4 resolved",
            "h/Use.java:8 resolved"
        ]
    );
    // super.run() is the direct superclass's method; an inherited field is typed where it
    // is declared.
    let sup = implementations(&repo, "h/Leaf.java:5");
    assert_eq!(sup["method"]["type"], "h.Mid", "{sup:#}");
    assert_eq!(sup["entry"]["receiver"]["via"], "super");
    let field = implementations(&repo, "h/Leaf.java:6");
    assert_eq!(field["method"]["type"], "h.Repo", "{field:#}");
    assert_eq!(
        field["entry"]["receiver"]["declaration"]["path"],
        "h/Base.java"
    );
    // A method of Object, on a hierarchy entirely in the sources, is declared outside them.
    let object = implementations(&repo, "h/Use.java:5");
    assert_eq!(object["status"], "other", "{object:#}");
    // An interface's method, when a superclass is outside the sources, may be implemented
    // there; an enum's implicit methods are declared outside them.
    let wide = implementations(&repo, "h/Use.java:6");
    assert_eq!(wide["status"], "ambiguous", "{wide:#}");
    assert!(
        wide["reason"].as_str().unwrap().contains("outside"),
        "{wide:#}"
    );
    // A platform supertype whose methods are known adds no other overload: Closeable
    // declares only close().
    let res = implementations(&repo, "h/Use.java:9");
    assert_eq!(res["status"], "resolved", "{res:#}");
    assert_eq!(res["method"]["type"], "h.Res");
    let tag = implementations(&repo, "h/Use.java:7");
    assert_eq!(tag["status"], "unresolved", "{tag:#}");
    assert!(
        tag["reason"].as_str().unwrap().contains("outside"),
        "{tag:#}"
    );
}

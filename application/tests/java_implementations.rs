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
            format!("{restock}:18 resolved"),
            format!("{restock}:20 ambiguous"),
            format!("{restock}:25 unresolved"),
            format!("{restock}:26 unresolved"),
            format!("{controller}:13 resolved"),
        ]
    );
    let sites = qualified["callers"].as_array().unwrap();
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
    assert_eq!(
        callers(&orders),
        [format!("{SHOP}/Restock.java:24 resolved")]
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
    assert!(text.contains("callers: 5\n"), "{text}");
    assert!(
        text.contains(
            "implementations (possible, by declared types only; not an observed execution): 2\n"
        ),
        "{text}"
    );
    assert!(!text.contains("incomplete"), "{text}");
}

//! `craft locate --reach`: bounded walks over resolved Java calls and possible dispatch, forward
//! and in reverse, on the graded Java callers fixture and on call graphs with cycles, a diamond
//! and fan-out past a limit. Steps are exact, ambiguous and unresolved calls stay open instead
//! of being followed, and the same question answers the same steps whatever the indexing order.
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

fn fixture_files() -> Vec<(String, String)> {
    let mut found = Vec::new();
    files(Path::new(FIXTURE), Path::new(FIXTURE), &mut found);
    found.sort();
    found
}

fn repo(prefix: &str, found: &[(String, String)]) -> Repo {
    let borrowed: Vec<(&str, &str)> = found
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    Repo::new(prefix, &borrowed)
}

fn run(repo: &Repo, args: &[&str]) -> Value {
    let mut argv: Vec<String> = ["locate", "--root", repo.path()]
        .into_iter()
        .map(str::to_string)
        .collect();
    argv.extend(args.iter().map(|a| a.to_string()));
    let outcome = craft_application::cli::run_structured(&argv);
    assert_eq!(outcome.exit_code, 0, "{}", outcome.stderr);
    serde_json::from_str(&outcome.stdout).unwrap()
}

/// `depth from -kind-> to path:line` of every step.
fn steps(result: &Value) -> Vec<String> {
    result["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            format!(
                "{} {} -{}-> {} {}:{}",
                s["depth"],
                s["from"].as_str().unwrap(),
                s["kind"].as_str().unwrap(),
                s["to"].as_str().unwrap(),
                s["at"]["path"].as_str().unwrap(),
                s["at"]["line"]
            )
        })
        .collect()
}

/// `status path:line` of every open call.
fn open(result: &Value) -> Vec<String> {
    result["open"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            format!(
                "{} {}:{} in {}",
                o["status"].as_str().unwrap(),
                o["call"]["path"].as_str().unwrap_or("-"),
                o["call"]["line"],
                o["at"].as_str().unwrap()
            )
        })
        .collect()
}

fn names(result: &Value) -> Vec<String> {
    result["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn reverse_from_an_interface_method_reaches_its_callers_and_the_test_above_them() {
    let repo = repo("reach-reverse", &fixture_files());
    let result = run(&repo, &["--reach", "com.acme.shop.Store.save(String)"]);
    assert_eq!(result["status"], "resolved", "{result:#}");
    assert_eq!(result["direction"], "reverse");
    assert_eq!(result["start"], "com.acme.shop.Store.save(String)");
    let restock = format!("{SHOP}/Restock.java");
    assert_eq!(
        steps(&result),
        [
            format!(
                "1 com.acme.shop.Handler.handle() -calls-> com.acme.shop.Store.save(String) {SHOP}/Handler.java:11"
            ),
            format!(
                "1 com.acme.shop.Restock.restock(String) -calls-> com.acme.shop.Store.save(String) {restock}:18"
            ),
            "1 com.acme.web.StoreController.put(Store) -calls-> com.acme.shop.Store.save(String) src/main/java/com/acme/web/StoreController.java:13".to_string(),
            "2 com.acme.shop.HandlerTest.savesTheOrder() -test-calls-> com.acme.shop.Handler.handle() src/test/java/com/acme/shop/HandlerTest.java:9".to_string(),
        ]
    );
    // An ambiguous overload, an undeclared receiver and an expression receiver stay open and
    // are not followed; the unrelated Cart.save and the archive's Store never appear.
    let start = "com.acme.shop.Store.save(String)";
    assert_eq!(
        open(&result),
        [
            format!("ambiguous {restock}:20 in {start}"),
            format!("unresolved {restock}:25 in {start}"),
            format!("unresolved {restock}:26 in {start}"),
        ]
    );
    assert!(
        !steps(&result)
            .iter()
            .any(|s| s.contains("Cart") || s.contains("archive"))
    );
    let test = &result["nodes"].as_array().unwrap()[4];
    assert_eq!(test["id"], "com.acme.shop.HandlerTest.savesTheOrder()");
    assert_eq!(test["test"], true);
    assert_eq!(test["depth"], 2);
    // The call through the injected field cites the field it goes through.
    let first = &result["steps"][0];
    assert_eq!(first["basis"]["receiver"]["via"], "field");
    assert_eq!(first["at"]["excerpt"], "store.save(\"order\");");
    // Nothing is left past the depth reached: the test has no callers.
    assert!(result.get("truncated").is_none(), "{result:#}");
    assert_eq!(result["coverage"]["complete"], true);
}

#[test]
fn a_response_field_getter_reaches_its_reader_and_test_but_not_a_same_named_getter() {
    let repo = repo("reach-field", &fixture_files());
    let start = "com.acme.web.OrderResponse.getLegacyStatus()";
    let result = run(&repo, &["--reach", start]);
    assert_eq!(result["status"], "resolved", "{result:#}");
    assert_eq!(
        steps(&result),
        [
            format!(
                "1 com.acme.web.ReceiptPrinter.print(OrderResponse) -calls-> {start} src/main/java/com/acme/web/ReceiptPrinter.java:5"
            ),
            "2 com.acme.web.ReceiptPrinterTest.printsTheStatus() -test-calls-> com.acme.web.ReceiptPrinter.print(OrderResponse) src/test/java/com/acme/web/ReceiptPrinterTest.java:9".to_string(),
        ]
    );
    // Shipment declares the same field and getter; its reader is another type's call, not a use
    // of the response.
    assert!(!names(&result).iter().any(|n| n.contains("Shipment")));
    assert!(open(&result).is_empty(), "{result:#}");
    assert_eq!(result["coverage"]["complete"], true);
}

#[test]
fn forward_from_an_interface_method_shows_both_candidates_and_the_downstream_writer() {
    let repo = repo("reach-forward", &fixture_files());
    let result = run(
        &repo,
        &[
            "--reach",
            "com.acme.shop.Store.save(String)",
            "--direction",
            "forward",
            "--depth",
            "4",
        ],
    );
    assert_eq!(
        steps(&result),
        [
            format!(
                "1 com.acme.shop.Store.save(String) -may-dispatch-> com.acme.shop.FileStore.save(String) {SHOP}/FileStore.java:8"
            ),
            format!(
                "1 com.acme.shop.Store.save(String) -may-dispatch-> com.acme.shop.MemoryStore.save(String) {SHOP}/MemoryStore.java:10"
            ),
            format!(
                "2 com.acme.shop.FileStore.save(String) -calls-> com.acme.shop.Db.save(String) {SHOP}/FileStore.java:13"
            ),
            format!(
                "3 com.acme.shop.Db.save(String) -calls-> com.acme.shop.Writer.write(String) {SHOP}/Db.java:11"
            ),
        ]
    );
    // Both profile-dependent implementations: annotations never select one.
    assert_eq!(result["steps"][0]["basis"]["relation"], "implements");
    assert!(result.get("truncated").is_none(), "{result:#}");
    assert_eq!(result["coverage"]["complete"], true);
    // The default depth stops before the writer's own body and says so.
    let short = run(
        &repo,
        &[
            "--reach",
            "com.acme.shop.Store.save(String)",
            "--direction",
            "forward",
        ],
    );
    assert_eq!(short["truncated"]["reason"], "depth");
    assert_eq!(
        short["truncated"]["unexpanded"],
        serde_json::json!(["com.acme.shop.Writer.write(String)"])
    );
    assert_eq!(short["coverage"]["complete"], false);
    assert_eq!(steps(&short), steps(&result));
}

#[test]
fn reverse_from_one_implementation_includes_the_interface_callers_as_possibly_affected() {
    let repo = repo("reach-implementation", &fixture_files());
    let result = run(&repo, &["--reach", "com.acme.shop.FileStore.save(String)"]);
    let steps = steps(&result);
    assert_eq!(
        steps[0],
        format!(
            "1 com.acme.shop.Store.save(String) -may-dispatch-> com.acme.shop.FileStore.save(String) {SHOP}/FileStore.java:8"
        )
    );
    assert!(steps.contains(&format!(
        "2 com.acme.shop.Handler.handle() -calls-> com.acme.shop.Store.save(String) {SHOP}/Handler.java:11"
    )));
    assert!(
        steps
            .iter()
            .any(|s| s.contains("-test-calls-> com.acme.shop.Handler.handle()"))
    );
    // A call on the downstream Db.save is a call of another type's method, never one of this.
    assert!(!steps.iter().any(|s| s.contains("Db.")));
}

#[test]
fn a_generated_repository_method_is_a_boundary_and_its_call_stays_ambiguous() {
    let repo = repo("reach-boundary", &fixture_files());
    let repository = run(
        &repo,
        &[
            "--reach",
            "com.acme.shop.OrderRepository.findBySku",
            "--direction",
            "forward",
        ],
    );
    assert_eq!(repository["steps"].as_array().unwrap().len(), 0);
    let boundary = repository["boundaries"][0]["reason"].as_str().unwrap();
    assert!(
        boundary.contains("zero known implementations"),
        "{boundary}"
    );
    assert!(boundary.contains("JpaRepository"), "{boundary}");
    // From the caller: the repository call is open, the unrelated Cart.save is its own target.
    let restock = run(
        &repo,
        &[
            "--reach",
            "com.acme.shop.Restock.restock(String)",
            "--direction",
            "forward",
            "--depth",
            "1",
        ],
    );
    assert!(open(&restock).contains(&format!(
        "ambiguous {SHOP}/Restock.java:24 in com.acme.shop.Restock.restock(String)"
    )));
    let steps = steps(&restock);
    assert!(
        steps
            .iter()
            .any(|s| s.contains("-calls-> com.acme.shop.Cart.save(String)"))
    );
    assert!(
        steps
            .iter()
            .any(|s| s.contains("-calls-> com.acme.archive.Store.save(String)"))
    );
    assert!(!steps.iter().any(|s| s.contains("findBySku")));
}

#[test]
fn an_entry_that_names_no_single_method_is_answered_with_its_alternatives() {
    let repo = repo("reach-entry", &fixture_files());
    let ambiguous = run(&repo, &["--reach", "Store.save(String)"]);
    assert_eq!(ambiguous["status"], "ambiguous");
    assert_eq!(ambiguous["alternatives"].as_array().unwrap().len(), 2);
    let missing = run(&repo, &["--reach", "com.acme.shop.Store.remove"]);
    assert_eq!(missing["status"], "not-found");
    // A call site works as an entry: the walk starts at the method the call reaches.
    let from_call = run(&repo, &["--reach", &format!("{SHOP}/Handler.java:11")]);
    assert_eq!(from_call["start"], "com.acme.shop.Store.save(String)");
}

#[test]
fn the_same_question_answers_the_same_steps_whatever_the_indexing_order() {
    let all = fixture_files();
    let once = repo("reach-once", &all);
    let ask = [
        "--reach",
        "com.acme.shop.Store.save(String)",
        "--direction",
        "forward",
        "--depth",
        "4",
    ];
    let first = run(&once, &ask);
    assert_eq!(run(&once, &ask), first);
    // Index half the sources first, then the rest, in the reverse order of paths.
    let (early, late) = all.split_at(all.len() / 2);
    let mut late = late.to_vec();
    late.reverse();
    let staged = repo("reach-staged", &late);
    run(&staged, &ask);
    for (path, text) in early.iter().rev() {
        staged.write(path, text);
    }
    let second = run(&staged, &ask);
    for field in ["nodes", "steps", "open", "boundaries"] {
        assert_eq!(first[field], second[field], "{field}");
    }
    assert_eq!(second["coverage"]["complete"], true, "{second:#}");
}

const GRAPH: &str = "package g;\n\nclass A {\n    void self(int n) { if (n > 0) { self(n - 1); } }\n    void ping() { pong(); }\n    void pong() { ping(); }\n    void top() { left(); right(); }\n    void left() { bottom(); }\n    void right() { bottom(); }\n    void bottom() {}\n";

fn graph() -> Repo {
    let mut source = GRAPH.to_string();
    let fan: String = (0..30).map(|i| format!("f{i:02}(); ")).collect();
    source.push_str(&format!("    void fan() {{ {fan}}}\n"));
    for i in 0..30 {
        source.push_str(&format!("    void f{i:02}() {{}}\n"));
    }
    source.push_str("}\n");
    Repo::new("reach-graph", &[("src/g/A.java", &source)])
}

#[test]
fn recursion_mutual_calls_and_a_diamond_are_expanded_once() {
    let repo = graph();
    let recursion = run(&repo, &["--reach", "g.A.self(int)"]);
    assert_eq!(names(&recursion), ["g.A.self(int)"]);
    assert_eq!(
        steps(&recursion),
        ["1 g.A.self(int) -calls-> g.A.self(int) src/g/A.java:4"]
    );
    assert!(recursion.get("truncated").is_none());

    let mutual = run(&repo, &["--reach", "g.A.ping()", "--direction", "forward"]);
    assert_eq!(names(&mutual), ["g.A.ping()", "g.A.pong()"]);
    assert_eq!(
        steps(&mutual),
        [
            "1 g.A.ping() -calls-> g.A.pong() src/g/A.java:5",
            "2 g.A.pong() -calls-> g.A.ping() src/g/A.java:6",
        ]
    );

    let diamond = run(&repo, &["--reach", "g.A.top()", "--direction", "forward"]);
    assert_eq!(
        names(&diamond),
        ["g.A.top()", "g.A.left()", "g.A.right()", "g.A.bottom()"]
    );
    assert_eq!(
        steps(&diamond),
        [
            "1 g.A.top() -calls-> g.A.left() src/g/A.java:7",
            "1 g.A.top() -calls-> g.A.right() src/g/A.java:7",
            "2 g.A.left() -calls-> g.A.bottom() src/g/A.java:8",
            "2 g.A.right() -calls-> g.A.bottom() src/g/A.java:9",
        ]
    );
    assert_eq!(diamond["coverage"]["complete"], true);
}

#[test]
fn fan_out_past_a_limit_stops_with_its_reason_and_a_stable_prefix() {
    let repo = graph();
    let walk = |extra: &[&str]| {
        let mut args = vec!["--reach", "g.A.fan()", "--direction", "forward"];
        args.extend_from_slice(extra);
        run(&repo, &args)
    };
    let full = walk(&[]);
    assert_eq!(full["steps"].as_array().unwrap().len(), 30);
    assert!(full.get("truncated").is_none());

    let nodes = walk(&["--max-nodes", "10"]);
    assert_eq!(nodes["truncated"]["reason"], "nodes");
    assert_eq!(nodes["truncated"]["limit"], 10);
    assert_eq!(names(&nodes).len(), 10);
    assert_eq!(steps(&nodes), steps(&full)[..9]);
    assert_eq!(nodes["coverage"]["complete"], false);

    let examined = walk(&["--max-steps", "5"]);
    assert_eq!(examined["truncated"]["reason"], "steps");
    assert_eq!(steps(&examined), steps(&full)[..5]);
}

#[test]
fn text_output_lists_each_step_with_its_place_and_what_stays_open() {
    let repo = repo("reach-text", &fixture_files());
    let argv: Vec<String> = [
        "locate",
        "--root",
        repo.path(),
        "--reach",
        "com.acme.shop.Store.save(String)",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let outcome = craft_application::cli::run(&argv);
    assert_eq!(outcome.exit_code, 0, "{}", outcome.stderr);
    let text = outcome.stdout;
    assert!(
        text.starts_with(
            "reverse from com.acme.shop.Store.save(String): 5 methods, 4 steps; possible by declared types, not observed\n"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "2 com.acme.shop.HandlerTest.savesTheOrder() -test-calls-> com.acme.shop.Handler.handle() at src/test/java/com/acme/shop/HandlerTest.java:9\n"
        ),
        "{text}"
    );
    assert!(
        text.contains(&format!("open ambiguous {SHOP}/Restock.java:20 in ")),
        "{text}"
    );
    assert!(!text.contains("incomplete"), "{text}");
}

#[test]
fn walk_options_are_checked() {
    let repo = graph();
    for (args, message) in [
        (
            vec!["--depth", "2"],
            "--depth is supported by locate --reach",
        ),
        (
            vec!["--reach", "g.A.top()", "--direction", "up"],
            "--direction is forward or reverse",
        ),
        (
            vec!["--reach", "g.A.top()", "--depth", "0"],
            "--depth is a whole number from 1 to 16",
        ),
        (
            vec!["--reach", "g.A.top()", "--callers", "top"],
            "locate takes one structural question",
        ),
    ] {
        let mut argv: Vec<String> = ["locate", "--root", repo.path()]
            .into_iter()
            .map(str::to_string)
            .collect();
        argv.extend(args.iter().map(|a| a.to_string()));
        let outcome = craft_application::cli::run_structured(&argv);
        assert_ne!(outcome.exit_code, 0);
        assert!(outcome.stderr.contains(message), "{}", outcome.stderr);
    }
}

use super::*;

fn takes(subcommand: &str, words: &str) -> Takes {
    let calls = Calls::default();
    let words: Vec<&str> = words.split(' ').filter(|word| !word.is_empty()).collect();
    assert!(calls.wanted(subcommand, &words));
    calls.into_vec().remove(0).takes
}

fn paths(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| (*path).to_owned()).collect()
}

#[test]
fn a_call_says_what_it_takes_from_the_working_tree() {
    for (words, expected) in [
        ("-A", Takes::All),
        ("--all", Takes::All),
        ("-u", Takes::Tracked),
        ("-A api", Takes::Paths(paths(&["api"]))),
        (". 2>&1", Takes::Paths(paths(&["."]))),
        ("-- 'a.txt' > /dev/null", Takes::Paths(paths(&["a.txt"]))),
        ("-p a.txt", Takes::Nothing),
        ("-N a.txt", Takes::Nothing),
        ("--dry-run .", Takes::Nothing),
    ] {
        assert_eq!(takes("add", words), expected, "add {words}");
    }
    for (words, expected) in [
        ("-m x", Takes::Nothing),
        ("-m x 2>&1", Takes::Nothing),
        ("-F - <<EOF", Takes::Nothing),
        ("-am x", Takes::Tracked),
        ("--all --message x", Takes::Tracked),
        // `a` in the value of `-m` is no flag.
        ("-mall", Takes::Nothing),
        ("-Sabc -m x", Takes::Nothing),
        ("-m x a.txt", Takes::Only(paths(&["a.txt"]))),
        ("-i a.txt -m x", Takes::Paths(paths(&["a.txt"]))),
        ("--amend --no-edit", Takes::Nothing),
        ("-p", Takes::Nothing),
    ] {
        assert_eq!(takes("commit", words), expected, "commit {words}");
    }
    assert!(!Calls::default().wanted("status", &[]));
}

#[test]
fn a_file_the_command_stages_first_is_not_taken_as_staged() {
    let partly = [
        Partly {
            file: "/p/api/a.txt".into(),
            tracked: true,
        },
        Partly {
            file: "/p/api/gone.txt".into(),
            tracked: false,
        },
    ];
    let left = |takes: Takes, directory: Option<&str>| -> Vec<String> {
        let calls = [
            (takes, directory.map(str::to_owned)),
            (Takes::Nothing, Some("/p".to_owned())),
        ];
        staged_only(&partly, &calls, "/p")
            .iter()
            .map(|file| file.file.clone())
            .collect()
    };
    let both = ["/p/api/a.txt", "/p/api/gone.txt"];
    let spec = |spec: &str| Takes::Paths(paths(&[spec]));
    assert_eq!(left(Takes::Nothing, Some("/p")), both);
    assert!(left(Takes::All, None).is_empty());
    assert_eq!(left(Takes::Tracked, None), ["/p/api/gone.txt"]);
    for (named, directory) in [
        (".", "/p"),
        ("api", "/p"),
        ("./api/", "/p"),
        ("*.txt", "/p/api"),
        ("api/*.txt", "/p"),
        ("../api", "/p/docs"),
        (":/", "/p/docs"),
        ("/p/api", "/elsewhere"),
    ] {
        assert!(left(spec(named), Some(directory)).is_empty(), "{named}");
    }
    assert_eq!(left(spec("api/a.txt"), Some("/p")), ["/p/api/gone.txt"]);
    for (named, directory) in [
        ("ap", Some("/p")),
        (".", Some("/p/docs")),
        ("$F", Some("/p")),
        (".", None),
    ] {
        assert_eq!(left(spec(named), directory), both, "{named}");
    }
    // A commit of named files leaves the rest of the index out; words that name none do not.
    let only = |spec: &str| left(Takes::Only(paths(&[spec])), Some("/p"));
    assert!(only("api/a.txt").is_empty());
    assert_eq!(only("message"), both);
}

//! Commands whose effect leaves the machine for other people: publishing a package, image or
//! release, deploying to an environment, and posting to a code host. Each is recognized by its
//! executable and subcommand words; a dry run or a snapshot build passes. Package runners
//! (`npx`, `bunx`, `pnpm dlx`, `npm exec`) are seen through to the tool they start. A deploy
//! from a script, a `make` target or a plain `curl` request is outside what the words show.
use super::basename;
use crate::review::api_writes;

/// Publishing a package, container image or release.
pub const PUBLISH: &str = "publish-release";
/// Changing a deployed environment.
pub const DEPLOY: &str = "deploy-environment";
/// Creating or changing pull requests, issues, comments and other code-host content.
pub const POST: &str = "post-to-code-host";

/// Options that take the next word as their value when written apart, across the tools
/// recognized here, so the value is not read as a subcommand.
const VALUE_OPTIONS: [&str; 24] = [
    "-n",
    "--namespace",
    "--context",
    "--kube-context",
    "--kubeconfig",
    "-H",
    "--host",
    "--config",
    "-c",
    "-C",
    "--prefix",
    "--registry",
    "--manifest-path",
    "-w",
    "--workspace",
    "--filter",
    "--region",
    "--profile",
    "--project",
    "--scope",
    "--token",
    "--cwd",
    "-R",
    "--repo",
];

/// Package names whose executable has another name, as `npx` is given them.
const PACKAGE_BINARIES: [(&str, &str); 6] = [
    ("netlify-cli", "netlify"),
    ("firebase-tools", "firebase"),
    ("@changesets/cli", "changeset"),
    ("@vscode/vsce", "vsce"),
    ("aws-cdk", "cdk"),
    ("@railway/cli", "railway"),
];

/// The rule a command breaks by what it sends out, if any.
pub fn rule(executable: &str, args: &[String]) -> Option<&'static str> {
    if let Some((executable, args)) = launched(executable, args) {
        return rule(&executable, args);
    }
    if rehearsal(args) {
        return None;
    }
    let words = positional(args);
    let call = Call {
        executable,
        args,
        first: words.first().copied().unwrap_or_default(),
        second: words.get(1).copied().unwrap_or_default(),
        words: &words,
    };
    if call.publishes() {
        Some(PUBLISH)
    } else if call.deploys() {
        Some(DEPLOY)
    } else if call.posts() {
        Some(POST)
    } else {
        None
    }
}

/// The tool a package runner starts, by its executable name, with its arguments.
fn launched<'a>(executable: &str, args: &'a [String]) -> Option<(String, &'a [String])> {
    let rest = match executable {
        "npx" | "bunx" | "pnpx" => args,
        "pnpm" | "yarn" | "bun" | "npm" => {
            let at = args.iter().position(|word| !word.starts_with('-'))?;
            match (executable, args[at].as_str()) {
                ("pnpm" | "yarn", "dlx" | "exec") | ("bun", "x") | ("npm", "exec" | "x") => {
                    &args[at + 1..]
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    let mut index = 0;
    while let Some(word) = rest.get(index).filter(|word| word.starts_with('-')) {
        // `npx -p pkg tool`, `npm exec --package pkg -- tool`: the package is not the tool.
        index += if matches!(word.as_str(), "-p" | "--package") {
            2
        } else {
            1
        };
    }
    let (package, args) = rest.get(index..)?.split_first()?;
    Some((binary(package), args))
}

/// The executable a package runner starts for `package`, its version left off.
fn binary(package: &str) -> String {
    let name = match package.char_indices().skip(1).find(|(_, c)| *c == '@') {
        Some((at, _)) => &package[..at],
        None => package,
    };
    PACKAGE_BINARIES
        .iter()
        .find(|(known, _)| *known == name)
        .map_or_else(|| basename(name).to_owned(), |(_, bin)| (*bin).to_owned())
}

/// A dry run, which shows what would be sent without sending it.
fn rehearsal(args: &[String]) -> bool {
    args.iter().any(|word| {
        matches!(word.as_str(), "--dry-run" | "--dryrun")
            || word
                .strip_prefix("--dry-run=")
                .is_some_and(|mode| mode != "none")
    })
}

/// The words that are neither options nor an option's value written apart.
fn positional(args: &[String]) -> Vec<&str> {
    let mut words = Vec::new();
    let mut value = false;
    for word in args {
        if std::mem::take(&mut value) {
            continue;
        }
        if word.starts_with('-') {
            value = VALUE_OPTIONS.contains(&word.as_str());
        } else {
            words.push(word.as_str());
        }
    }
    words
}

struct Call<'a> {
    executable: &'a str,
    args: &'a [String],
    first: &'a str,
    second: &'a str,
    words: &'a [&'a str],
}

impl Call<'_> {
    fn flag(&self, name: &str) -> bool {
        self.args.iter().any(|word| word == name)
    }

    fn has(&self, word: &str) -> bool {
        self.words.contains(&word)
    }

    fn publishes(&self) -> bool {
        let (first, second) = (self.first, self.second);
        match self.executable {
            "npm" => matches!(first, "publish" | "unpublish" | "deprecate"),
            "pnpm" | "bun" | "poetry" | "uv" | "flit" | "hatch" | "pdm" | "vsce" | "ovsx"
            | "lerna" | "changeset" => first == "publish",
            "yarn" => first == "publish" || (first == "npm" && second == "publish"),
            "cargo" => matches!(first, "publish" | "yank"),
            "twine" => first == "upload",
            "gem" => matches!(first, "push" | "yank"),
            "nuget" => first == "push",
            "dotnet" => first == "nuget" && second == "push",
            "mvn" | "mvnw" => self.has("deploy") || self.has("release:perform"),
            "gradle" | "gradlew" => self.words.iter().any(|task| {
                let task = task.rsplit(':').next().unwrap_or(task);
                task.starts_with("publish") && !task.ends_with("ToMavenLocal")
            }),
            "docker" | "podman" => {
                first == "push"
                    || (matches!(first, "image" | "manifest") && second == "push")
                    || (matches!(first, "build" | "buildx") && self.flag("--push"))
            }
            "buildah" | "helm" => first == "push",
            "pod" => first == "trunk" && second == "push",
            "mix" => first == "hex.publish",
            // Without a command, GoReleaser releases.
            "goreleaser" => matches!(first, "" | "release") && !self.flag("--snapshot"),
            "semantic-release" => !self.flag("-d"),
            "gh" | "glab" => {
                first == "release" && matches!(second, "create" | "upload" | "edit" | "delete")
            }
            _ => false,
        }
    }

    fn deploys(&self) -> bool {
        let (first, second) = (self.first, self.second);
        match self.executable {
            "terraform" | "tofu" | "terragrunt" => {
                matches!(first, "apply" | "destroy")
                    || (matches!(first, "run-all" | "run") && matches!(second, "apply" | "destroy"))
            }
            "pulumi" => matches!(first, "up" | "update" | "destroy"),
            "cdk" => matches!(first, "deploy" | "destroy"),
            "sam" => matches!(first, "deploy" | "delete"),
            "serverless" | "sls" => matches!(first, "deploy" | "remove"),
            "kubectl" | "oc" => match first {
                "apply" | "create" | "delete" | "replace" | "patch" | "scale" | "set" | "edit"
                | "drain" => true,
                "rollout" => !matches!(second, "status" | "history"),
                _ => false,
            },
            "helm" => matches!(
                first,
                "install" | "upgrade" | "uninstall" | "delete" | "rollback"
            ),
            "wrangler" => self.has("deploy") || self.has("publish"),
            // Without a command, the Vercel CLI deploys.
            "vercel" => {
                matches!(
                    first,
                    "deploy" | "promote" | "rollback" | "redeploy" | "remove" | "rm"
                ) || self.flag("--prod")
                    || (first.is_empty()
                        && !["--help", "-h", "--version", "-v"]
                            .iter()
                            .any(|flag| self.flag(flag)))
            }
            "netlify" | "fly" | "flyctl" | "eb" => first == "deploy",
            "firebase" => self.words.iter().any(|word| word.ends_with("deploy")),
            "gcloud" => self.has("deploy"),
            "az" => self.has("deploy") || (self.has("deployment") && self.has("create")),
            "aws" => matches!(
                (first, second),
                (
                    "cloudformation",
                    "deploy" | "create-stack" | "update-stack" | "delete-stack"
                ) | (
                    "lambda",
                    "update-function-code" | "update-function-configuration" | "publish-version"
                ) | ("ecs", "update-service")
                    | ("deploy", "create-deployment")
                    | ("elasticbeanstalk", "update-environment")
            ),
            "railway" => matches!(first, "up" | "deploy" | "redeploy"),
            "kamal" => matches!(first, "deploy" | "redeploy" | "rollback"),
            "docker" => first == "stack" && second == "deploy",
            "heroku" => matches!(first, "container:release" | "releases:rollback"),
            _ => false,
        }
    }

    fn posts(&self) -> bool {
        let (first, second) = (self.first, self.second);
        match self.executable {
            "gh" => match first {
                "pr" => matches!(
                    second,
                    "create"
                        | "merge"
                        | "comment"
                        | "review"
                        | "close"
                        | "reopen"
                        | "edit"
                        | "ready"
                ),
                "issue" => matches!(
                    second,
                    "create" | "comment" | "close" | "reopen" | "edit" | "delete" | "transfer"
                ),
                "repo" => matches!(second, "create" | "delete" | "edit" | "archive" | "rename"),
                "gist" => matches!(second, "create" | "edit" | "delete"),
                "workflow" => second == "run",
                "run" => matches!(second, "rerun" | "cancel"),
                "api" => api_writes(self.args),
                _ => false,
            },
            "glab" => match first {
                "mr" => matches!(
                    second,
                    "create" | "merge" | "note" | "close" | "reopen" | "update" | "approve"
                ),
                "issue" => matches!(
                    second,
                    "create" | "note" | "close" | "reopen" | "update" | "delete"
                ),
                "ci" => second == "run",
                "api" => api_writes(self.args),
                _ => false,
            },
            _ => false,
        }
    }
}

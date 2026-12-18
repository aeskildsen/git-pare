//! Branches that git-pare never deletes.
//!
//! These branches are protected without any setting:
//!
//! - the default branch of the repository, and
//! - the branches `main`, `master`, `trunk` and `develop`.
//!
//! The option `--unprotect` takes a name out of this list. The option
//! `--protect` adds names. A name from `--protect` always wins.
//!
//! The comparison branch (`--base`) is not here: git-pare never reports it.

/// Branch names that git-pare protects in each repository.
const DEFAULT_NAMES: [&str; 4] = ["main", "master", "trunk", "develop"];

pub struct Protection {
    protect: Vec<String>,
    unprotect: Vec<String>,
    default_branch: Option<String>,
}

impl Protection {
    pub fn new(protect: &[String], unprotect: &[String], default_branch: Option<String>) -> Self {
        Self {
            protect: protect.to_vec(),
            unprotect: unprotect.to_vec(),
            default_branch,
        }
    }

    /// True if git-pare must not delete the branch `name`. For a branch on the
    /// remote, `name` is the name without the remote.
    pub fn protects(&self, name: &str) -> bool {
        if self.protect.iter().any(|p| glob(p, name)) {
            return true;
        }
        let built_in =
            DEFAULT_NAMES.contains(&name) || self.default_branch.as_deref() == Some(name);
        built_in && !self.unprotect.iter().any(|u| glob(u, name))
    }
}

/// True if `name` matches `pattern`. `*` matches any characters, also `/`.
/// `?` matches one character. Any other character matches itself.
fn glob(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    // The position after the last `*`, and the name position it matched to.
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p + 1, n));
                p += 1;
            }
            Some(&c) if c == '?' || c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((sp, sn)) => {
                    // Let the last `*` take one more character.
                    star = Some((sp, sn + 1));
                    p = sp;
                    n = sn + 1;
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn glob_matches() {
        assert!(glob("main", "main"));
        assert!(glob("release/*", "release/1.0"));
        assert!(glob("release/*", "release/1/hotfix"));
        assert!(glob("*", "anything"));
        assert!(glob("a*c", "abc"));
        assert!(glob("a*c", "ac"));
        assert!(glob("a*b*c", "aXbYbZc"));
        assert!(glob("fix-?", "fix-1"));
    }

    #[test]
    fn glob_does_not_match() {
        assert!(!glob("main", "main2"));
        assert!(!glob("main", "domain"));
        assert!(!glob("release/*", "release"));
        assert!(!glob("a*c", "ab"));
        assert!(!glob("fix-?", "fix-"));
        assert!(!glob("fix-?", "fix-12"));
        assert!(!glob("", "x"));
    }

    #[test]
    fn default_names_and_default_branch_are_protected() {
        let p = Protection::new(&[], &[], Some("stable".to_owned()));
        for name in ["main", "master", "trunk", "develop", "stable"] {
            assert!(p.protects(name), "{name}");
        }
        assert!(!p.protects("feat"));
        assert!(!p.protects("mainline"));
    }

    #[test]
    fn unprotect_takes_out_a_built_in_name() {
        let p = Protection::new(
            &[],
            &strings(&["develop", "stable"]),
            Some("stable".to_owned()),
        );
        assert!(!p.protects("develop"));
        assert!(!p.protects("stable"));
        assert!(p.protects("main"));
    }

    #[test]
    fn protect_adds_and_wins() {
        let p = Protection::new(&strings(&["release/*", "develop"]), &strings(&["*"]), None);
        assert!(p.protects("release/1"));
        assert!(p.protects("develop"));
        assert!(!p.protects("main"));
    }
}

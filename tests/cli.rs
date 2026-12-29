use std::path::{Path, PathBuf};
use std::process::Command;

use assert_cmd::prelude::*;
use predicates::prelude::*;

fn find_runner() -> Option<String> {
    for (key, value) in std::env::vars() {
        if key.starts_with("CARGO_TARGET_") && key.ends_with("_RUNNER") && !value.is_empty() {
            return Some(value);
        }
    }
    None
}

// Sample code from
// https://github.com/assert-rs/assert_cmd/issues/139, supports
// cross-compiled binaries.
fn get_base_command() -> Command {
    let mut cmd;
    let path = assert_cmd::cargo_bin!("difft");
    if let Some(runner) = find_runner() {
        let mut runner = runner.split_whitespace();
        cmd = Command::new(runner.next().unwrap());
        for arg in runner {
            cmd.arg(arg);
        }
        cmd.arg(path);
    } else {
        cmd = Command::new(path);
    }
    cmd
}

#[test]
fn no_such_files() {
    let mut cmd = get_base_command();

    cmd.arg("no_such_file").arg("no_such_file_either");
    cmd.assert().failure().code(2);
}

#[test]
fn inline() {
    let mut cmd = get_base_command();

    cmd.arg("--display=inline")
        .arg("sample_files/simple_1.js")
        .arg("sample_files/simple_2.js");
    cmd.assert().success();
}

#[test]
fn inline_unchanged_lines_between_changes() {
    let mut cmd = get_base_command();

    cmd.arg("--display=inline")
        .arg("sample_files/cli_tests/gitconfig_1.gitconfig")
        .arg("sample_files/cli_tests/gitconfig_2.gitconfig");

    let url_rx = r#"(?m)^\s*7\s+\[url "ssh://git@github\.com"\]$"#;
    let url_lines = predicate::str::is_match(url_rx).unwrap().count(2);

    let blank_rx = r"(?m)^\s*6\s*$";
    let blank_lines = predicate::str::is_match(blank_rx).unwrap().count(2);

    cmd.assert().stdout(url_lines.and(blank_lines));
}

#[test]
fn binary_changed() {
    let mut cmd = get_base_command();

    cmd.arg("--display=inline")
        .arg("img/logo.png")
        .arg("/dev/null");

    let predicate_fn = predicate::str::contains("Binary file removed");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn binary_override() {
    let mut cmd = get_base_command();

    cmd.arg("--override-binary=*.js")
        .arg("sample_files/simple_1.js")
        .arg("sample_files/simple_2.js");
    let predicate_fn = predicate::str::contains("Binary file modified");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn has_changes_default_exit_code() {
    let mut cmd = get_base_command();

    cmd.arg("sample_files/simple_1.js")
        .arg("sample_files/simple_2.js");
    cmd.assert().success();
}

#[test]
fn has_changes_requested_exit_code() {
    let mut cmd = get_base_command();

    cmd.arg("--exit-code")
        .arg("sample_files/simple_1.js")
        .arg("sample_files/simple_2.js");
    cmd.assert().failure().code(1);
}

#[test]
fn ignore_comments() {
    let mut cmd = get_base_command();

    cmd.arg("--ignore-comments")
        .arg("sample_files/comma_and_comment_1.js")
        .arg("sample_files/comma_and_comment_2.js");

    let predicate_fn = predicate::str::contains("No syntactic changes");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn check_only() {
    let mut cmd = get_base_command();

    cmd.arg("--check-only")
        .arg("sample_files/simple_1.js")
        .arg("sample_files/simple_2.js");

    let predicate_fn = predicate::str::contains("Has syntactic changes");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn check_only_text_file() {
    let mut cmd = get_base_command();

    cmd.arg("--check-only")
        .arg("sample_files/text_1.txt")
        .arg("sample_files/text_2.txt");

    let predicate_fn = predicate::str::contains("Has changes");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn text_changes_at_end_doesnt_crash() {
    let mut cmd = get_base_command();

    cmd.arg("sample_files/cli_tests/changes_at_end_1.txt")
        .arg("sample_files/cli_tests/changes_at_end_2.txt");

    cmd.assert().success();
}

/// Regression test for https://github.com/Wilfred/difftastic/issues/995.
#[test]
fn out_of_order_hunk_doesnt_crash() {
    let mut cmd = get_base_command();

    cmd.arg("--color=never")
        .arg("sample_files/cli_tests/out_of_order_hunk_1.py")
        .arg("sample_files/cli_tests/out_of_order_hunk_2.py");

    let predicate_fn = predicate::str::contains("preset_services={");
    cmd.assert().success().stdout(predicate_fn);
}

#[test]
fn makefile_text_as_atom() {
    let mut cmd = get_base_command();

    cmd.arg("sample_files/cli_tests/makefile_1.mk")
        .arg("sample_files/cli_tests/makefile_2.mk");

    let predicate_fn = predicate::str::contains("CCFLAGS");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn bash_semicolon_to_newline() {
    let mut cmd = get_base_command();

    cmd.arg("sample_files/cli_tests/bash_semicolon_newline_1.sh")
        .arg("sample_files/cli_tests/bash_semicolon_newline_2.sh");

    let predicate_fn = predicate::str::contains("No syntactic changes");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn bash_newline_removal_is_a_change() {
    let mut cmd = get_base_command();

    cmd.arg("--exit-code")
        .arg("sample_files/cli_tests/bash_newline_join_1.sh")
        .arg("sample_files/cli_tests/bash_newline_join_2.sh");

    let predicate_fn = predicate::str::contains("No syntactic changes").not();
    cmd.assert().failure().code(1).stdout(predicate_fn);
}

#[test]
fn yaml_parse_errors() {
    let mut cmd = get_base_command();

    cmd.arg("sample_files/cli_tests/bad_yaml_1.yml")
        .arg("sample_files/cli_tests/bad_yaml_2.yml");

    let predicate_fn = predicate::str::contains("exceeded DFT_PARSE_ERROR_LIMIT");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn list_languages() {
    let mut cmd = get_base_command();

    cmd.arg("--list-languages");

    let predicate_fn = predicate::str::contains("TOML");
    cmd.assert().stdout(predicate_fn);

    let predicate_fn = predicate::str::contains("*.toml");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn test_mime_type_false_positive() {
    let mut cmd = get_base_command();

    cmd.arg("sample_files/cli_tests/x_mod_false_positive.js")
        .arg("sample_files/cli_tests/empty.js");

    let predicate_fn = predicate::str::contains("JavaScript");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn slightly_invalid_utf8() {
    let mut cmd = get_base_command();

    cmd.arg("sample_files/cli_tests/MainWindowViewModel.cs")
        .arg("/dev/null");

    let predicate_fn = predicate::str::contains("using");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn directory_arguments() {
    let mut cmd = get_base_command();

    cmd.arg("sample_files/dir_1").arg("sample_files/dir_2");

    let predicate_fn =
        predicate::str::contains("only_in_1.c").and(predicate::str::contains("only_in_2.rs"));
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn git_style_arguments_rename() {
    let mut cmd = get_base_command();

    cmd.arg("elisp_oldname.el")
        .arg("sample_files/elisp_1.el")
        .arg("lhs_hash_placeholder")
        .arg("lhs_mode_placeholder")
        .arg("sample_files/elisp_2.el")
        .arg("rhs_hash_placeholder")
        .arg("rhs_mode_placeholder")
        .arg("elisp_newname.el")
        .arg("similarity_placeholder");
    let predicate_fn = predicate::str::contains("Renamed");
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn git_style_arguments_new_file() {
    let mut cmd = get_base_command();

    cmd.arg("simple.txt")
        .arg("/dev/null")
        .arg(".")
        .arg(".")
        .arg("sample_files/simple_1.txt")
        .arg("abcdef1234")
        .arg("100644");
    let predicate_fn = predicate::str::contains("File permissions changed").not();
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn drop_different_path_starts() {
    let mut cmd = get_base_command();

    cmd.arg("sample_files/dir_1/clojure.clj")
        .arg("sample_files/dir_2/clojure.clj");
    let predicate_fn = predicate::str::contains("dir_2/clojure.clj").not();
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn dump_tree_sitter() {
    let mut cmd = get_base_command();

    cmd.arg("--dump-ts")
        .arg("sample_files/simple_1.js")
        .arg("sample_files/simple_2.js");
    cmd.assert().success();
}

#[test]
fn dump_syntax() {
    let mut cmd = get_base_command();

    cmd.arg("--dump-syntax")
        .arg("sample_files/simple_1.js")
        .arg("sample_files/simple_2.js");
    cmd.assert().success();
}

#[test]
fn walk_hidden_items() {
    let mut cmd = get_base_command();

    cmd.args(["sample_files/hidden_1", "sample_files/hidden_2"]);

    let predicate_fn =
        predicate::str::contains(format!(".hidden{}doc.txt", std::path::MAIN_SEPARATOR))
            .and(predicate::str::contains(".hidden.txt"))
            .and(predicate::str::contains("before"))
            .and(predicate::str::contains("after"));
    cmd.assert().stdout(predicate_fn);
}

#[test]
fn git_unmerged_files() {
    let mut cmd = get_base_command();

    cmd.args(["sample_files/simple_1.js"]);
    cmd.env("GIT_EXEC_PATH", "/usr/lib/git-core");

    let predicate_fn = predicate::str::contains("Unmerged path");
    cmd.assert().stdout(predicate_fn);
}

/// Bash where comments, a multiline string and statement terminators
/// all end at, or span, a line ending.
const OLD_SH: &str = concat!(
    "# A comment\n",
    "echo a; echo b # trailing comment\n",
    "echo \"multi\n",
    "line\"\n",
);
/// `OLD_SH` with a changed comment, and a newline instead of `;`. The
/// multiline string is unchanged, unless its line ending differs.
const NEW_SH: &str = concat!(
    "# A comment\n",
    "echo a\n",
    "echo b # trailing comment changed\n",
    "echo \"multi\n",
    "line\"\n",
);

fn crlf(src: &str) -> String {
    src.replace('\n', "\r\n")
}

/// Write `files` to the directory `name` in this test's scratch
/// space, and return the directory.
fn write_files(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for (file_name, content) in files {
        std::fs::write(dir.join(file_name), content).unwrap();
    }
    dir
}

/// Run difftastic with `args` in `dir`, with the default --strip-cr,
/// and return its stdout.
fn stdout_in_dir(dir: &Path, args: &[&str]) -> String {
    let mut cmd = get_base_command();
    cmd.env_remove("DFT_STRIP_CR").current_dir(dir).args(args);
    let output = cmd.assert().success().get_output().stdout.clone();
    String::from_utf8(output).unwrap()
}

#[test]
fn crlf_diff_same_as_lf() {
    let lf = write_files("crlf_diff/lf", &[("old.sh", OLD_SH), ("new.sh", NEW_SH)]);
    let mixed = write_files(
        "crlf_diff/mixed",
        &[("old.sh", OLD_SH), ("new.sh", &crlf(NEW_SH))],
    );
    let all_crlf = write_files(
        "crlf_diff/crlf",
        &[("old.sh", &crlf(OLD_SH)), ("new.sh", &crlf(NEW_SH))],
    );

    // Without colors, the output doesn't show which tokens changed.
    let args = ["--color=always", "old.sh", "new.sh"];
    let expected = stdout_in_dir(&lf, &args);
    assert!(expected.contains("changed"));

    assert_eq!(stdout_in_dir(&mixed, &args), expected);
    assert_eq!(stdout_in_dir(&all_crlf, &args), expected);
}

#[test]
fn crlf_only_change_is_no_change() {
    let dir = write_files(
        "crlf_only",
        &[("lf.sh", OLD_SH), ("crlf.sh", &crlf(OLD_SH))],
    );

    let mut cmd = get_base_command();
    cmd.env_remove("DFT_STRIP_CR")
        .current_dir(dir)
        .args(["--exit-code", "lf.sh", "crlf.sh"]);
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("No changes."));
}

#[test]
fn crlf_conflicts_same_as_lf() {
    let conflicts = concat!(
        "echo a # comment\n",
        "<<<<<<< ours\n",
        "echo b # old\n",
        "=======\n",
        "echo b # new\n",
        ">>>>>>> theirs\n",
    );
    let lf = write_files("crlf_conflicts/lf", &[("conflicts.sh", conflicts)]);
    let all_crlf = write_files("crlf_conflicts/crlf", &[("conflicts.sh", &crlf(conflicts))]);

    let args = ["--color=always", "conflicts.sh"];
    let expected = stdout_in_dir(&lf, &args);
    assert!(expected.contains("'ours' with 'theirs'"));

    assert_eq!(stdout_in_dir(&all_crlf, &args), expected);
}

#[test]
fn crlf_dumps_same_as_lf() {
    let lf = write_files("crlf_dumps/lf", &[("old.sh", OLD_SH)]);
    let all_crlf = write_files("crlf_dumps/crlf", &[("old.sh", &crlf(OLD_SH))]);

    for flag in ["--dump-ts", "--dump-syntax", "--dump-syntax-dot"] {
        let args = [flag, "old.sh"];
        assert_eq!(
            stdout_in_dir(&all_crlf, &args),
            stdout_in_dir(&lf, &args),
            "{flag}"
        );
    }
}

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

fn editorconfig_output(args: &[&str], dft_tab_width: Option<&str>) -> Vec<u8> {
    let mut cmd = get_base_command();
    cmd.env_remove("DFT_TAB_WIDTH")
        .env("DFT_WIDTH", "80")
        .args(["--display=inline", "--color=never"])
        .args(args);
    if let Some(tab_width) = dft_tab_width {
        cmd.env("DFT_TAB_WIDTH", tab_width);
    }

    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "difft failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn explicit_tab_width_output(args: &[&str], tab_width: usize) -> Vec<u8> {
    let tab_width = format!("--tab-width={tab_width}");
    let mut explicit_args = vec![tab_width.as_str()];
    explicit_args.extend_from_slice(args);
    editorconfig_output(&explicit_args, None)
}

fn assert_editorconfig_tab_width(args: &[&str], tab_width: usize) {
    let automatic = editorconfig_output(args, None);
    let expected = explicit_tab_width_output(args, tab_width);
    assert_eq!(
        String::from_utf8_lossy(&automatic),
        String::from_utf8_lossy(&expected)
    );

    let different = explicit_tab_width_output(args, tab_width + 1);
    assert_ne!(automatic, different);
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
fn editorconfig_tab_width_from_indent_size() {
    let paths = [
        "sample_files/cli_tests/editorconfig/old/a.nix",
        "sample_files/cli_tests/editorconfig/new/a.nix",
    ];
    assert_editorconfig_tab_width(&paths, 2);
}

#[test]
fn editorconfig_tab_width_overrides_indent_size() {
    let paths = [
        "sample_files/cli_tests/editorconfig/old/b.c",
        "sample_files/cli_tests/editorconfig/new/b.c",
    ];
    assert_editorconfig_tab_width(&paths, 6);
}

#[test]
fn editorconfig_tab_width_default() {
    let paths = [
        "sample_files/cli_tests/editorconfig_default/old.txt",
        "sample_files/cli_tests/editorconfig_default/new.txt",
    ];
    assert_editorconfig_tab_width(&paths, 4);
}

#[test]
fn editorconfig_tab_width_environment_override() {
    let paths = [
        "sample_files/cli_tests/editorconfig/old/a.nix",
        "sample_files/cli_tests/editorconfig/new/a.nix",
    ];
    let automatic = editorconfig_output(&paths, None);
    let overridden = editorconfig_output(&paths, Some("9"));
    assert_eq!(overridden, explicit_tab_width_output(&paths, 9));
    assert_ne!(overridden, automatic);
}

#[test]
fn editorconfig_tab_width_git_arguments() {
    let args = [
        "sample_files/cli_tests/editorconfig/new/a.nix",
        "sample_files/cli_tests/editorconfig/old/a.nix",
        "lhs_hash_placeholder",
        "100644",
        "sample_files/cli_tests/editorconfig/new/a.nix",
        "rhs_hash_placeholder",
        "100644",
    ];
    assert_editorconfig_tab_width(&args, 2);
}

#[test]
fn editorconfig_tab_width_git_rename_arguments() {
    let args = [
        "sample_files/cli_tests/editorconfig/old/a.nix",
        "sample_files/cli_tests/editorconfig/old/a.nix",
        "lhs_hash_placeholder",
        "100644",
        "sample_files/cli_tests/editorconfig/new/a.nix",
        "rhs_hash_placeholder",
        "100644",
        "sample_files/cli_tests/editorconfig/new/a.nix",
        "similarity_placeholder",
    ];
    assert_editorconfig_tab_width(&args, 2);
}

#[test]
fn editorconfig_tab_width_conflicts() {
    let paths = ["sample_files/cli_tests/editorconfig/conflict.nix"];
    assert_editorconfig_tab_width(&paths, 2);
}

#[test]
fn editorconfig_tab_width_directory_arguments() {
    let args = [
        "--sort-paths",
        "sample_files/cli_tests/editorconfig/old",
        "sample_files/cli_tests/editorconfig/new",
    ];
    let automatic = editorconfig_output(&args, None);

    let mut expected = explicit_tab_width_output(
        &[
            "sample_files/cli_tests/editorconfig/old/a.nix",
            "sample_files/cli_tests/editorconfig/new/a.nix",
        ],
        2,
    );
    expected.extend(explicit_tab_width_output(
        &[
            "sample_files/cli_tests/editorconfig/old/b.c",
            "sample_files/cli_tests/editorconfig/new/b.c",
        ],
        6,
    ));

    assert_eq!(
        String::from_utf8_lossy(&automatic),
        String::from_utf8_lossy(&expected)
    );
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

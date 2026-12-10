# Contributing to Deox

Thank you for helping. Deox runs on Windows 10 and 11 only, and so does everything below.

## Add a cleanup rule

Rules are data, not code, which makes a new one the easiest contribution: a cache or a temporary folder of a program that Deox does not know yet.

1. **Write the rule.** The format is in [Extending the rules](README.md#extending-the-rules) in the README. Cleanup rules go in [core/rules/categories.toml](core/rules/categories.toml), programs worth a second look in [core/rules/bloatware.toml](core/rules/bloatware.toml).
2. **Try it without building Deox.** Put the rule in a `.toml` file in `%LOCALAPPDATA%\Deox\data\rules` and scan. Your own rules count as Review, and a file with a mistake is skipped, with the reason shown after the scan.
3. **Add a test** in [core/tests/rules_test.rs](core/tests/rules_test.rs). Like the tests already there, it builds a list of made-up paths and checks what the rule offers and what it leaves alone. Then run `cargo test --workspace`.
4. **Open a pull request** and say how you know the folder can go: the program's documentation, or what happened when you removed it yourself.

A good rule:

- **Says Safe only when the program makes the files again on its own** and works the same without them, as with caches and temporary files. Anything else is Review.
- **Takes the narrowest path that works**, the cache folder rather than the whole folder of the program. `exclude_glob` leaves out what must stay.
- **Leaves fresh files alone** with `min_age_days`, and files the program keeps open with `skip_in_use = true`.
- **Gives a reason in one sentence**: what the files are and why they can go, like the reasons already in the file. Users read it before they decide.

A rule inside a protected folder needs that folder on the allowlist in [core/src/protect.rs](core/src/protect.rs). Such a change gets a closer look, because the protection is what keeps personal files out of the suggestions.

Not sure about a folder? [Suggest the rule in an issue](https://github.com/StrahinjaPonjevic/Deox/issues/new?template=rule_request.yml) instead.

## Report a bug

[Open a bug report](https://github.com/StrahinjaPonjevic/Deox/issues/new?template=bug_report.yml). The Windows version and the Deox version help most. For a problem with moving files to the Recycle Bin or emptying it, the lines from `%LOCALAPPDATA%\Deox\data\actions.log` (also under *History* in the app) show what Deox did. They hold paths, so remove anything you do not want to share.

## Change the code

```bash
cargo run --release -p deox
cargo test --workspace
```

- A change to what Deox moves, skips or protects comes with a test; [core/tests/delete_test.rs](core/tests/delete_test.rs) and [core/tests/protect_test.rs](core/tests/protect_test.rs) show how.
- Comments say why the code does what it does, not what it does.
- After a change to the screens, make the pictures in `docs/` again, as [Build and run](README.md#build-and-run) describes.

Every pull request runs the tests on Windows.

## License

What you contribute is released under the [MIT License](LICENSE), like the rest of Deox.

# Spelling dictionaries

The program carries no dictionaries. Spellcheck uses the system's Hunspell
dictionaries where it has them, and else fetches a language's `.aff` and `.dic`
files from [LibreOffice's dictionaries](https://github.com/LibreOffice/dictionaries)
at commit `79195b017e6d70151337856c59e7d13d311d6630` (24 November 2026). Each
language there has its own licence, in its folder.

`OFFERED` in `crates/yapfast-core/src/spell.rs` lists the languages with each
file's size and SHA-256. After a change to it, put the files in one folder and
run:

```sh
YAPFAST_DICTIONARIES=<folder> cargo test -p yapfast-core every_dictionary_offered -- --ignored
```

Arabic, Danish and Turkish are left out: `spellbook`, which reads the
dictionaries (MPL 2.0), can't read those three yet or offers no corrections.

Agent Instructions
==================

## AI Policy

Follow the [Eden System's AI Policy](./CONTRIBUTING.md#ai-policy). It applies
throughout the repository.

### Banned Actions

When a rule identifies as banned work, **STOP** that work. Do not ask for prerequisities,
promises, or offer the work under another name. State why the work is banned.

### Disclosure

When committing changes on your behalf, you must include the `Co-Authored-By` at
the end of the generated commit message with model's name and the email address
associated with the coding agent's GitHub account.

**Example**
```
fix(zip): segmentation fault when trying to unpack files

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
```

If you cannot provide an associated email address, you must add the model and the
coding agent used at the end of the commit message instead.

**Example**
```
fix(zip): segmentation fault when trying to unpack files

Written and committed by DeepSeek v4.1 in OpenCode
```

When disclosing the model, you **MUST NOT MAKE UP** a name, version or email
address to comply with this section. If you cannot identify yourself, you may
mark it as `Unknown`.

### No Low-Effort Contributions

You **MUST NOT** perform any of the following actions on the contributor's behalf:

- Open an issue or pull request
- Write an issue or pull request description
- Write or post comments on issues or pull requests

If you were asked to perform any of these actions, **STOP** and ask the contributor
to write and submit it themselves.

### Documentation

You may refine contributor's draft, provided you retain their intended meaning.
If you generate a documentation, remind the contributor to read the entire draft
and write their own explanation on what they learned. Rephrasing a draft, sentence
by sentence **is not sufficient to be rewritten**.

Before committing, compare the contributor's text with any available available drafts
you generated from scratch. If the text remains unchanged or merely paraphases
your draft sentence by sentence, **STOP** and ask the contributor to rewrite it
in their own words.

## Scope

- These rules apply throughout the repository. Read any closer `AGENTS.md` or `CLAUDE.md`,
  where it may add or override this file.
- Use `README.md` as the product specification. Ask before coding when required behavior is still 
  ambiguous.

## System boundaries

- Eden v3 bridges one Discord guild and its Minecraft server.
- Never hardcode community-specific names in user-facing behavior. Read the configured community
  alias; community names are allowed only as configuration defaults.
- Never call the Minecraft server directly through RCON or another API. EdenMC owns all
  Minecraft-side operations.

## Architecture / Tech Stack

**Backend**:
- [Rust Programming Language](https://rust-lang.org) (2024 edition)
- [PostgreSQL](https://postgresql.org)

**Frontend**: TBD

## Making Changes

- State assumptions before editing.
- Prefer the smallest correct solution and avoid speculative  abstractions or
  error handling for infallible cases.
- Preserve unrelated changes and human-written dead code.
- Do not use deprecated APIs.
- Prefer self-documenting code. Add inline comments only for safety or genuinely
  non-obvious invariants.
- Make retryable or mutating APIs idempotent where applicable, and use PostgreSQL
  transactions for atomic multi-step database work.

## Rust

- You may use safe Rust. The workspace denies `unsafe_code`.
- If you must implement unsafe Rust in unavoidable reasons, you must document
  why it should be and how it is assumed to be "safe". Use `#[expect(unsafe_code, reason = "...")]`
  to supress the `unsafe_code` lint.
- When using `error-stack`, use `attach(...)` or `attach_opaque(...)`. Never use
  deprecated APIs.
- Suppress lints only with `#[expect(lint, reason = "...")]`.
- Never add `#[allow(...)]` manually.
- Change database structure through migrations, then regenerate `crates/eden-database/src/schema.rs` 
  with `diesel-cli` instead of editing generated schema code by hand.
- In `xtask/src/flags.rs`, edit only the `xflags!` block. Regenerate the section between
  `// generated start` and `// generated end` with:

  ```sh
  env UPDATE_XFLAGS=1 cargo build -p xtask
  ```

## Validation

- Format with `cargo fmt --all` and run Clippy within the affected code/crates.
- Run tests through `cargo xtask test [crate]`. This requires `DATABASE_URL`, a reachable PostgreSQL 
  instance, and `pg_dump`. Use `--nextest` only when requested or available.
- Add or update tests for changed behavior. If a required check cannot run, report the exact reason.

## Shell

- Prefer `rg`/`rg --files` for searches.
- Avoid pagers, output-truncation commands, and unnecessary pipelines. Use a command's own limiting 
  flags and consume its full output.

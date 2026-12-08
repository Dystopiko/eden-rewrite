---
name: human-code
description: |
  Write, refactor, or review code in any programming language so it reads like a careful human
  engineer wrote it: small focused files, intent-revealing names, guard clauses, and comments
  that explain why, ordering constraints, and known gaps instead of restating the code. Use when
  writing new code, adding inline comments, cleaning up AI-looking code, or when the user says
  "/human-code", "write it like a human", "make this readable", or "comment this properly".
  Docstrings and doc comments follow the documentator skill.
license: MIT
metadata:
  author: memothelemo
  version: "1.0.0"
---

# Human Code

Write code that a teammate can open cold, read top to bottom once, and change safely. The code
says what happens. Comments say why it happens that way, what would break if it changed, and what
is still missing.

These rules work the same in every language. Apply them with each language's own idioms: its
naming case, doc-comment syntax, error handling, and module system. If the repository already has
conventions (formatter, linter, naming, comment style), follow those first. This skill fills the
gaps and sets the defaults.

See [references/examples.md](references/examples.md) for before/after rewrites in several
languages.

## Workflow

1. Read the surrounding files before writing. Match their declaration order, naming, formatting,
   and how much they comment.
2. Write the code so it is clear with no comments at all.
3. Add comments only where a reader would otherwise stop and ask "why?" or "is this a bug?".
4. Re-read your diff as a stranger. Delete every comment that repeats the line under it.

## Structure

**One main concept per file, and keep files short.** Aim for files someone can read in one
sitting, usually well under 200 lines. A file that keeps growing usually holds two ideas. Split by
responsibility. Line count alone is a weak reason to split.

**Order declarations the same way in every file:**

1. Imports
2. Constants
3. Event or callback types
4. Shared or global state
5. Public fields, properties, or exported types
6. Private state
7. Constructor, initializer, or setup function
8. Public functions and methods
9. Lifecycle hooks (startup, shutdown, request or message handlers)
10. Private helpers, in roughly the order they are first called

Skip the sections a language or file doesn't have. A module without classes still goes
imports → constants → types → public functions → private helpers.

**Guard clauses first, then the main path.** Exit early on the boring cases so the real work sits
at the lowest indentation level. Keep a trivial guard on one line where the formatter allows it:

```
if not rows: return []
if request.id in in_flight: return
```

**Validate at boundaries, trust inside.** Public functions and constructors check their inputs and
fail with the most specific error the language offers, naming the bad argument in a short
sentence. Private helpers assume valid input. Put range limits where the value is stored (a
setter, a constructor, a "new" function) so every caller gets them for free.

**Derive state, don't toggle it.** Keep one source of truth and write a single `refresh...`
function that recomputes everything from it. Call it from every handler instead of flipping flags
in several places.

```
refresh_toolbar():
    save_button.enabled = document.is_dirty and not document.read_only
    undo_button.enabled = history.can_undo()
```

**State machines are an enum plus one transition function.** Match every case explicitly. The
fallback case logs the unhandled value and returns without changing state.

**Workers report, owners decide.** A lower-level component reports what happened
(`upload_finished`, `upload_failed`, `cancel_requested`) and does not decide what happens next.
The owner that created it handles retries, navigation, or cleanup, and wires every handler in one
block where they can be read together.

**Prefer readable repetition over clever indirection.** A route table of fifteen endpoints written
out one per line is easier to scan, diff, and grep than reflection, macros, or a generated table.
Abstract only once the third copy shows a real pattern, and never add an interface, factory, or
config option for a single caller "just in case".

**Extract a helper when it names something.** Pull code out when the call site reads better with
a verb phrase (`reject(request, "missing email")`, `close_with_error(conn, err)`), or when two
paths share the same failure handling. Don't extract one-use three-line functions just to shorten
a function.

**Restrictive by default.** Start private, immutable, and closed to extension (`const`, `final`,
`readonly`, `sealed`, unexported, no `mut`). Open things up only when a caller needs it.

**Unfinished is fine. Pretending is not.** An empty stub with an honest `TODO` beats a fake
implementation. Never invent behavior to make a stub look complete.

**Clean up what you set up.** If setup subscribes to events, starts timers, opens files or
connections, or registers listeners, teardown releases them in mirrored order, or the language's
scoped cleanup (`defer`, `with`, `using`, RAII, `try/finally`) handles it.

**Handle the errors that can happen.** Don't wrap code that can't fail in a catch-all. Where an
error can happen, handle it right there or let it propagate with context. Never swallow it
silently.

## Naming

- Use the language's naming case (`snake_case`, `camelCase`, `PascalCase`, `SCREAMING_SNAKE`).
  Don't import another language's habits.
- Full words for anything that lives longer than a few lines: `retry_count`, `invoice_total`,
  `connection_pool`. Short names (`i`, `idx`, `x`, `err`) only for loop counters and very local
  values. Widely known abbreviations (`url`, `id`, `db`) are fine.
- Booleans read as questions: `is_dirty`, `has_pending_writes`, `retry_enabled`.
- Event handlers are `on_<source>_<event>`: `on_upload_finished`, `on_connection_lost`.
  Functions that do the work are imperative verbs: `flush_queue`, `rebuild_index`, `reconnect`.
- Constants carry their unit in the name or in their doc comment: `REQUEST_TIMEOUT_MS`,
  `MAX_UPLOAD_BYTES`, or `POLL_INTERVAL` documented as "in seconds".
- Name the magic number, even if it is unlikely to change, and say why if naming it looks
  excessive.
- Make types visible where the language idiom allows it, so the reader sees what a value is at
  its declaration. Infer the type only when the right-hand side already makes it obvious, or the
  language community prefers inference.

## Comments

### What Earns a Comment

Write a comment when the code alone would leave a reader guessing about one of these:

- **Why this approach instead of the obvious one.**
  "Reuse the open connection instead of reconnecting. The TLS handshake costs more than the
  request itself."
- **Ordering or timing constraints.**
  "Load the env file before configuring the logger, since the logger reads `LOG_LEVEL`."
  "Run migrations before starting the workers, or they'll query the old schema."
- **Something that looks wrong but is deliberate.**
  "Comparing these timestamps as strings is safe, because they're all ISO 8601 in UTC."
- **A side effect a caller can't see.**
  "`save()` also invalidates this user's cache entry."
- **Why a log line or error message is shaped the way it is.**
  "Log the request ID, not the body, so the logs stay free of personal data."
- **Expected input → output**, when a mapping is easier to show than describe:

  ```
  "Hello, World!"  -> "hello-world"
  "  Déjà vu  "    -> "deja-vu"
  ```

- **Where the idea came from.** Put a link to the spec, algorithm, issue, or thread on the last
  line of the comment block.

### What Does Not Earn a Comment

- Restating the code: "Increment the counter", "Return the result".
- Narrating steps: "Step 1: ...", "Now we ...".
- Banners, dividers, and region markers: `===== Helpers =====`.
- Doc comments on every trivial private field, getter, or one-line forward.
- Change history ("Changed by...", "Fixed bug where..."). That belongs in commits.
- Hedging or salesmanship: "robust", "elegant", "comprehensive", "simply", "just".

### How Comments Read

- Plain, conversational English in full sentences. Use periods and commas, and leave out
  semicolons and dashes. "We" is fine: "if we already have a fresh token". Write like you are
  explaining it to the person at the next desk.
- A comment sits directly above the block it explains. Blank lines split a function into short
  "paragraphs", each with at most one heading comment.
- Longer reasoning uses several short paragraphs separated by an empty comment line:

  ```
  // Retry on a new connection, because the server closes the old one
  // after sending a 503.
  //
  // This only happens behind the load balancer, not in local development.
  ```

- When a debug-only path, feature flag, or platform branch changes behavior, say why at the
  branch.

### TODOs

A TODO names the specific missing behavior and sits exactly where it will be added:

```
TODO: Resume partial uploads instead of restarting from zero.
TODO: Handle the token expiring while a batch is still in flight.
```

Not "TODO: improve this" or "TODO: refactor". If you knowingly skip an edge case, leave a TODO
for it instead of silently ignoring it.

### Signed Notes

When the user tells you a shortcut or trade-off is deliberate (a cache that never evicts, an
assertion standing in for an unhandled case), record it as a note signed with their handle, so
the next reader knows it was a deliberate decision:

```
<handle>:
The cache never evicts on purpose. The dataset is small and fixed for this
release, so eviction would only add bugs.
```

Use the handle the user goes by (check `git config user.name` if unsure). Never sign notes with
your own name, and never invent a decision the user did not make.

### Doc Comments

Document the public surface and any private member whose purpose isn't obvious from its name.
Write those doc comments with the `documentator` skill, which covers what a docstring says, how
parameter entries read, units and ranges, caveats, and each language's doc format. Keeping one set
of rules in one place stops the two skills from drifting apart.

## Logging and Errors

- Prefix every log line with the owning module or type, then a lowercase message:
  `sync: uploaded 12 files`, `UploadQueue: retrying {path}`.
- Errors say what failed and where, with the value: `failed to write {absolute_path} ({error})`.
  Show absolute paths so users can find the file themselves.
- Keep very chatty logs to debug builds or debug log levels.
- Choose severity on purpose: info for state changes, warning for recoverable problems, error for
  broken invariants.

## Commits

Short imperative subject in sentence case with no type prefix and no trailing period:
`Add retry limit to uploader`, `Fix off-by-one in pagination`, `Allow exporting reports as CSV`.
Add a body only when the reason isn't obvious from the diff.

## Before You Finish

- [ ] Each new file has one responsibility and sits in the folder for its feature.
- [ ] Declarations follow the standard order.
- [ ] Names use the language's case and say what the thing is.
- [ ] Guard clauses come before the main path, and inputs are validated at public boundaries.
- [ ] No comment restates its line. Every remaining comment answers "why", "watch out", or
      "not done yet".
- [ ] Public API has doc comments written with the `documentator` skill.
- [ ] TODOs are specific and placed where the work goes.
- [ ] Log lines carry the module or type prefix.
- [ ] Nothing was abstracted for a single caller.

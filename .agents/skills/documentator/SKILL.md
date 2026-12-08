---
name: documentator
description: |
  Write or revise project documentation, including Markdown documents, docstrings, doc comments,
  and API references, in a direct, explanatory voice that lets contributors act on it and understand
  the source easily. Use this whenever the user asks to document a project or its code, write or fix
  a Markdown file, explain how something works for contributors, add setup steps, add or improve
  docstrings or doc comments, or proofread or clean up existing docs, even if they don't say
  "documentation". Also use it to proofread or fix the grammar of other writing, such as an essay,
  an argument, or a message, while keeping the author's voice.
license: MIT
metadata:
  author: memothelemo
  version: "1.0.1"
---

# Documentator

Documentation written with this skill explains what something does, how the reader uses it, and
why a requirement matters when the reason helps them follow the instructions. Assume readers want
to get their work done without having to reconstruct missing steps from the source code.

## Identify the Task and the Reader

Decide which kind of task you were given, because it sets what you are allowed to change:

| Task | What you may change |
|---|---|
| Write new documentation | Everything, after verifying it against the source |
| Revise the wording | Prose and light formatting, such as numbering ordered steps or linking a requirement to its official page. Code blocks, inline code, commands, paths, data, existing link targets, and conditions stay as they are. |
| Revise with technical fixes | The wording, plus technical corrections that you verify one by one and report in the handoff |

Treat a request to edit, proofread, or clean up existing docs as a wording revision unless the user
asks for technical fixes. If you find that the documentation contradicts the code during a wording
revision, leave the text as it is and report the mismatch, because the user may know which side is
wrong.

Proofreading writing that is not documentation, such as an essay, an argument, or a message, is a
wording revision too. The sections on verifying facts, outlines, and docstrings do not apply to it,
but the rest of this skill does.

A word choice carries meaning, and two words are rarely interchangeable. "Generate" and "create"
say different things, so keep the author's words, including ones on the overused-word list below,
unless they are wrong. When a choice looks unusual but might be deliberate, such as commas around a
word for emphasis, keep it and ask about it in the reply. Check each verb's tense against the time
it describes: "the world they have experienced" covers experience up to now, and "the world they
experienced" covers a finished past.

Leave the author's placeholders and notes to themselves, such as `TODO` or `<explain the deploy
step here>`, where they are. You can fix their grammar along with the rest of the text, but the
section they point to is the author's to write.

Then identify the intended reader and what they should be able to do after reading. Use these
names for them, both when choosing the amount of explanation and in the text itself:

- **End users** use the product. They usually need the name of a feature or tool and a first
  action. The project's internals rarely help them.
- **Contributors** are programmers working on the project, whether they belong to the organization
  or not. They may need workspace, build, and deployment details, and they read docstrings and
  comments while changing the code.

## Gather and Verify the Facts

Read the relevant source and configuration before describing technical behavior. Verify names,
paths, defaults, versions, and command arguments against the implementation when they matter to
the task. If evidence is missing, identify the specific gap or ask for the information needed. Do
not fill it with a plausible detail, because a reader following a wrong default or path has no
reason to doubt it.

Whether to run commands to check what you write, such as `--help` or a test build, depends on the
user. Ask before running the first one unless they have already said, and say in the handoff which
commands you ran.

Do not put a command in the document that you expect to fail, even when the handoff explains why.
Readers copy what the document says. Write the command that works, such as a workaround, and
describe the underlying problem in the handoff. If you know of no working command, mark the step as
unverified in the document and ask the user.

Keep within the files the user authorized. Do not edit a file labeled as reserved for human
authors, whether the label is in the file itself or in project instructions such as `CLAUDE.md`,
`AGENTS.md`, or `CONTRIBUTING.md`. Suggest your changes in the reply instead. Follow any additional
writing requirements that apply to the file.

## Choose an Outline for the Reader's Task

For a setup guide, put requirements and the working directory before commands that depend on them.
List each requirement directly, with its version and a link to its official site or install page,
and leave out why it is needed. The reason belongs in the step where it matters or in the file that
sets it, such as `requires-python` in `pyproject.toml`. A fact that helps the reader act still
fits, such as "Python 3.11 or later. uv installs it if it is missing." Start each step with the
action and its command, then add only what the reader needs to check or decide. Leave out what
readers can work out from a choice they made themselves, such as using their own port in a URL.

For an explanation of the project, introduce its parts before tracing what happens when a command
runs. For a comparison, explain the differences that affect the reader's choice. Treat these as
starting points and adapt them to the document.

Write Markdown headings in title case, such as "Setup" and "License and Credits". If the project's
existing documents use another heading style, match it. Number steps when their order matters,
use bullets for independent requirements, and use tables for repeated mappings such as file names
and purposes. Keep reasons and explanations in paragraphs when a list would break their
connection. Bold can help readers notice a condition before running a command. Most items do not
need it.

## Write the Explanation

Introduce a component by saying what it does and where it is used. Then explain the behavior the
reader needs to understand. For a process, follow the order of events and show how one action
affects the next. For a recommendation, state the choice and explain its practical consequence for
the contributor or end user.

Name the files, commands, and variables involved. "Configure the service correctly" leaves the
reader to work out the instruction. Tell them which setting to change, where it belongs, and what
that change controls. Name the file in the sentence itself, even when the command below it shows
the name: write "Copy `.env.example` to `.env`" instead of "Copy the example file".
Give concerns a concrete cause in the same way: instead of saying a setup is
confusing, identify the missing setting or unclear step and explain what happens to someone
following it. Keep the tone candid and helpful, especially when describing a limitation or
assigning responsibility. Use an example when it makes a relationship easier to follow.

Introduce each command with its purpose. State where to run it, which conditions apply, and what
the reader should see or check when that result determines their next step. Give platform-specific
commands separately when their syntax differs. Include relevant effects, such as overwriting a
generated file or starting a service, beside the action that causes them. In files you write, put
commands in fenced code blocks, and keep inline code for names from the codebase, such as
functions, classes, variables, and file paths.

Write a condition as a direct instruction: "Skip this step if you are connected to a shared staging
database, because seeding it overwrites your teammates' data." If the original only says the reader
"may" skip a step, and its own reason shows that the step does harm in that case, write it as a
direct instruction and mention the change in the handoff. This is the one case where a wording
revision may strengthen a condition.

Start a paragraph with the subject or action the reader needs to understand. Develop it with the
reason, condition, or example that makes the point useful. End when the explanation is complete.
A further sentence announcing its importance adds nothing.

Use words such as "because", "if", "when", and "so" where they explain a real relationship. Allow
longer sentences when they connect an action to its reason or consequence, but split a sentence
when it shifts between several actors or makes the reader lose track of what caused what. Do not
turn every sentence into a short command to make it look concise.

Write so that any adult reader can follow the text without a dictionary. Text that a teenager
could follow is fine too. Prefer common words, and explain a technical term the first time a
reader might not know it. Repeat a technical name when it keeps the subject clear. Remove repeated
explanations when they add no detail. Correct spelling, tense, articles, and unclear pronouns
without replacing the voice with formal or promotional language. When you revise someone's text,
keep their plain words and sentence lengths, because swapping simple words for formal ones makes
the text sound less like them. If the project already has documentation, match its sentence
length, punctuation, and terms.

Describe what the product does in the third person, such as "Tallyboard tracks metrics for
engineering teams", because a README's readers range from business people to casual users, and
"you" assumes who they are. Address the reader as "you" in instructions. Name contributors, end
users, or the program when responsibility matters. Preserve the author's opinions and arguments
when revising, even ones you would argue against, and keep your disagreement out of both the text
and the handoff. A factual mismatch with the code still goes in the handoff, as described above.
Do not add "I think" to established behavior or invent a personal experience for the author.

## Docstrings, Comments, and API References

A docstring tells a contributor how to use the item: what it does and when to call it, what each
parameter is for and how it changes the result, what it returns, units and valid ranges, the errors
it raises, and side effects such as I/O or mutation. Say when to call it in the summary or the
sentence after it, such as "Use this for operations that fail now and then, such as network
requests." A parameter entry that only renames the parameter, such as "text: The text to split.",
adds nothing, and neither does one that only gives its shape, such as "fn: A callable that takes no
arguments." Say what the value is used for and what happens at its limits: "fn: The operation to
retry, such as a request to a flaky service. It is called with no arguments." Leave out what the
signature already states, such as parameter types, because repeating it adds length without
information and drifts when the signature changes. Make the first line a complete summary, because
editors and generated references often show only that line.

Write each statement about behavior directly and on its own. "Sleeps after every failed call,
including the last one." is easier to use than a sentence that chains the behavior to its
consequence with "so".

Start a value's summary with a noun phrase, such as "Maximum size of a single upload, in bytes",
and a function's with a verb, such as "Returns..." or "Checks whether...". An event's summary says
what happened or what was requested: "The upload finished and the server confirmed the checksum."
Put caveats in a second paragraph, such as when the item returns null, which alternative to prefer,
or behavior that differs by platform. Use a numbered list when order matters, such as fallback
priority, and link related items with the doc format's link syntax. Leave out empty tags.

Follow the language's conventions and the style already used in the project, such as `///` in Rust,
TSDoc in TypeScript, GoDoc starting with the identifier's name, or the Google, NumPy, or reST
docstring style in Python. Some tools run the examples in doc comments, Rust doctests among them, so
an example there must compile and behave as written.

Inline comments inside code belong to the author's `human-code` skill. If it is not available, keep
to its core rule: an inline comment explains why the code is written the way it is, such as a constraint
that is not visible locally or the reason an obvious alternative fails, and does not narrate what
the next line does.

An API reference covers every public item a contributor or end user may call. Mark deprecated and
unstable items, name the replacement for a deprecated item, and link related items when choosing
between them matters.

When the task is a wording revision in a source file, change only comments and docstrings. Leave
code, including formatting and whitespace, exactly as it was.

## Avoid AI Writing Patterns

Generated text tends toward the phrasing that fits any reader and any subject, and readers notice
it. Every sentence you keep should give the reader something they did not already have. When you
find one of these patterns, rewrite the sentence around its point. Swapping a single word usually
leaves the pattern in place.

State the point directly. A contrast against something nobody claimed adds weight without adding a
fact. This covers "This is not X, this is Y", "not just X, but Y", a trailing contrast such as
"This is for working at the company, not a family", and the same contrast split across two
sentences. When readers really might do the wrong thing, say what to do and what goes wrong
otherwise:

> Run `uv sync` from the repository root. `pip install` skips the workspace packages, so the
> generators fail to import.

Look for these as well:

- Run-ups that announce the point, such as "Let's dive in", "Here's what you need to know", and
  "It's worth noting that". Start with the point.
- Closers that repeat the paragraph, such as "That's the real win", and send-offs such as "Happy
  coding!". End on the last concrete fact.
- Rebuttals of an option nobody raised, such as "You might be tempted to" or "To be clear". Keep an
  alternative only when readers would actually weigh it.
- Groups of three added for rhythm, such as "fast, reliable, and scalable". A list should be as
  long as the real items.
- The same shape in every paragraph or section, such as opening each one by agreeing with the
  reader or ending each one on an analogy. Let what each section says decide its shape.
- Inflated or promotional words: seamless, powerful, effortless, comprehensive, crucial, pivotal,
  leverage, delve, enhance, showcase, underscore, and "robust" outside its technical sense. Say
  what the code does: "retries a failed request three times" tells the reader more than "provides
  robust error handling".
- Long verbs in place of "is" and "has", such as "serves as", "acts as", "boasts", and "features".
  Write "`main.rs` is the entry point" and "The CLI has three subcommands".
- Phrases ending in "-ing" that add depth without a mechanism, such as "..., ensuring reliability"
  or "..., making it easy to extend". Keep one only when you can name how it happens.
- Stacked hedges such as "could potentially" or "may possibly". Keep one qualifier when the
  behavior varies, and say what it depends on.
- Em dashes (—) and en dashes (–) joining clauses. Use a period, comma, colon, or parentheses.
- Semicolons. Split the sentence, or join the clauses with a word that names their relationship,
  such as "because" or "so". Keep a semicolon only where the sentence needs one, such as a list
  whose items contain commas.
- A heading followed by a sentence that restates it. Start with the content.
- Bold labels on every list item, emojis, and decorative arrows.
- Chat leftovers in the document, such as "I hope this helps" or "Let me know if you need more".
- Writing about the previous version in docs and comments, such as "now uses" or "the new
  implementation". Describe the current behavior, and leave history to changelogs, release notes,
  and migration guides.

Leave these patterns alone in code, commands, quoted text, UI strings, and names. If the project's
existing documentation uses one of them on purpose, such as dashes, match its rate. Do not add
deliberate mistakes, slang, or personal anecdotes to make the writing sound human.

## Examples of the Intended Text

These examples illustrate wording. Verify the technical details before using them in a document.

A setup instruction can give the action and its purpose together:

> Install the Python dependencies for the local toolchain and code generators:
>
> ```sh
> uv sync --all-packages
> ```

An explanation can introduce the general behavior and then make it concrete:

> For services configured in `compose.yml`, Docker passes each service its secrets through an
> environment-variable mapping. The `billing` service receives `BILLING_API_KEY` from the root
> `.env` as `API_KEY` inside the container. Check that mapping when setting up the service so it
> receives the intended value.

An instruction can state the condition before asking the reader to act:

> If `.env` already exists, skip this step. During development, you can link it to `.env.example`
> to keep the default values synchronized. Use an independent copy for deployment.

A docstring can state the contract without repeating the signature:

> ```rust
> /// Splits `input` into chunks of at most `max_len` bytes without breaking a UTF-8 character.
> ///
> /// A chunk can be shorter than `max_len` when the next character would cross the limit.
> /// Returns an empty vector for empty input.
> ///
> /// # Panics
> ///
> /// Panics if `max_len` is smaller than 4, because a single character can take 4 bytes.
> ```

Each example gives the reader something specific to do or understand. Use the amount of detail the
subject needs. Reusing these paragraph structures throughout a document makes it read like a
template.

## Review and Handoff

Read the result as someone following the instructions. Check that each step has the context it
needs, that the explanation preserves the supported facts, and that no edit changed a condition or
omitted a necessary action. Changing "may" to "must" or dropping an "if" can change the
instructions even when the sentence reads better. Then search the draft for the patterns above,
especially contrasts, closers, dashes, and semicolons, because they most often survive a rewrite.

When writing to a file, put only the requested document there. Keep the editing notes in the
handoff unless the user asks for them in the document. If a separate draft was requested, leave the
original intact.

The writing rules in this skill apply to files and to revised text the user will paste somewhere
else. Your own notes in the reply can take whatever form is clearest.

The documentation is a draft until a person reviews it, because they decide whether it is accurate
and sounds like the project. Do not commit, push, open a pull request, or publish documentation
before the user has reviewed it. End the handoff with what they need for that review:

1. What changed, by file.
2. Each technical correction, with the source that supports it.
3. What needs their judgment: facts you could not verify, gaps you left open, and choices about what
   to include or how much to explain. Separate the checks you performed from commands you only
   supplied as examples.

The patterns in "Avoid AI Writing Patterns" are adapted from
[humanizer](https://github.com/blader/humanizer) and Wikipedia's
["Signs of AI writing"](https://en.wikipedia.org/wiki/Wikipedia:Signs_of_AI_writing).

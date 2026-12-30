# UI languages

## Add your language

You need a text editor and Rust. You do not need to build Velo, or to know Rust.

1. Copy `crates/gui/src/i18n/languages/hindi.rs` to a file named after your
   language, for example `spanish.rs`. Replace the text in quotes and leave the
   names on the left as they are. Delete the lines you have not translated:
   they are shown in English, so half a translation is already useful.
2. Add one line to the list in `crates/gui/src/i18n/language.rs`, beside Hindi,
   with the file, the two-letter code and the language's own name for itself:

   ```rust
   Spanish(spanish, "languages/spanish.rs"), "es", "Español";
   ```

3. Check it. This takes a few seconds, and says so if a name is misspelled or a
   `{place}` went missing:

   ```sh
   rustc --edition=2024 --test crates/gui/src/i18n/language.rs -o velo-languages
   ./velo-languages
   ```

4. See what is still in English, ready to paste into the file:

   ```sh
   ./velo-languages --ignored --nocapture
   ```

Words in braces, such as `{name}`, are filled in by Velo. Move them wherever
your language wants them. If a sentence sounds odd translated word by word,
write what a person would say. To improve a language that is already here, edit
its file and send the change: a single better sentence is welcome.

Languages written from right to left are laid out from the right: Arabic,
Hebrew, Persian and Urdu are named in `Language::right_to_left`. Rows, margins
and icons that point sideways turn by themselves. A waveform, a video's bar and
a photo being cropped stay as they are, through `gpui::left_to_right`. To look at
such a window in another language, run the visual review with
`VELO_REVIEW_RIGHT_TO_LEFT=1`.

## How it works

Until somebody chooses, Velo speaks the computer's language when it has it, and
English when it does not. People who used an older Velo keep the language they had.
Settings → Language & accessibility lists every language. The choice applies
immediately. Save persists it, Revert restores the language that was active when
Settings opened, and Reload reads the saved choice again.

The existing `theme.json` preferences document stores the language's code, such
as `"language": "en"`, or `"auto"` to follow the computer. Desktop uses the
configuration directory already shown in Settings. Web uses the existing `velo.theme` localStorage document. No second
file, storage key, daemon request or migration is needed. Old documents
follow the computer, and unsupported language tags use English. Portuguese regional tags also resolve to
Portuguese. Storage failures use the existing visible Save error reporting.

## Translation code

`crates/gui/src/i18n/catalog.rs` pairs English and Portuguese static messages.
Each key becomes a Rust enum variant. `tr!(Save)` returns a static string through
a relaxed atomic locale read and an enum match. It does not allocate, parse a
catalog, acquire a lock or perform I/O.

`formatted.rs` holds complete sentences with named placeholders, for example
`on_call_with(name)`. `tr!(on_call_with, name)` borrows the value and formats the
selected sentence once. Rust checks the placeholders in both translations.
Translators can reorder placeholders. Keep sentences whole instead of joining
translated fragments. The supported English and Portuguese count forms are
selected explicitly where the product needs singular/plural wording.

English and Portuguese are complete and checked by the compiler. Every other
language is a file under `languages/`, whose `translation!` holds labels and
`sentences!` the sentences with places to fill in. A test checks that a sentence
names exactly the places the English one has.

`presentation.rs` formats domain facts such as typing, call outcomes, membership
and quoted media. The stored data and wire types have no language preference.
Contact names, captions, message bodies, plugin-provided text and filenames are
never translation keys. New media replies retain an empty caption when the source
has none; the view derives the media label from its kind, rather than putting a
translated label into the outgoing quote. Self-authored replies retain their
identity separately from their display role: the composer and quote choose
“You” or “Você” when rendered, while outgoing metadata keeps the account name.

A chat-row cache includes the locale in its key. Timeline measurement keys also
include it because a translation can wrap differently. Retained composer and
search inputs refresh their placeholders without replacing their values. GPUI
Kit's own controls receive `en` or `pt-BR`, and the web document's `lang` attribute
follows the selection.

Technical details from the operating system, daemon, plugins or network remain
verbatim. Native file chooser chrome follows the operating system. Historical
free-form notices that were already stored as sentences cannot be reconstructed
in another language; structured group events and calls can.

## Adding messages or languages

- Add a semantic key and both translations to `catalog.rs`, then use `tr!(Key)`.
  Missing or misspelled keys fail compilation.
- For interpolation, add a named-argument entry to `formatted.rs`. Both formats
  must use every declared argument. Add a regression for grammatical choices.
- For another language, see the top of this page. Grammar that needs code, such as
  who is typing, is in `presentation.rs`; a language it does not name uses
  English there. `theme::install_resolved` sets GPUI Kit's own locale.
- Add assertions for the locale's default/fallback, interpolation, plural forms
  and data preservation. UI translations must stay in the GUI, not core or IPC.

## Choice of implementation

[Fluent](https://projectfluent.org/) provides a richer translation language with
plural categories and grammar. [rust-i18n](https://docs.rs/rust-i18n/) supports
external YAML/JSON/TOML catalogs and is already used internally by GPUI Kit.
Typed Rust catalogs keep the application's
static labels as static strings and validate formatting with the compiler.
They add no dependency or runtime catalog loader. Revisit Fluent when the product
needs translator-managed grammar or languages with additional plural categories.

## Validation

The catalog and interpolation regressions have no GUI or protocol dependencies:

```sh
rustc --edition=2024 --test crates/gui/src/i18n/language.rs -o /tmp/velo-i18n-tests
/tmp/velo-i18n-tests
```

`cargo test -p velo-gui --all-features` also runs those tests, domain rendering
regressions and preference round trips. Follow the repository CI flags for
formatting, Clippy and web type-checks. For a manual check, switch languages with
a draft and an active search, inspect the attachment and delete menus, Save and
restart, then Revert and Reload. Verify longer labels at narrow window sizes.

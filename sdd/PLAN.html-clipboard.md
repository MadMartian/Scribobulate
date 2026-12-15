# Plan: HTML Clipboard (copy and paste)

**Status: drafted (mac seat, 2026-12-14), revised twice after operator annotations. Built; what remains is [Follow-up validation](#follow-up-validation-after-implementation), on real hardware.** The rubrics are now [TDD](TDD.md) §29.

## Problem

Moving content between Scribobulate and other applications loses structure in both directions.

- **Out**: a copy puts Markdown source on the clipboard ([TDD §1.11](TDD.md), §2.8). Slack, Excel, Outlook and the like receive literal `**`, `|` and `#`. The operator's own case: select a whole table in the preview and paste it into a Slack DM.
- **In**: pasting from a browser, Excel, Slack or a document editor inserts flat text. Structure the source had (a table, a list, a link, a heading) is gone.

Goal: **approximate-fidelity HTML copy and paste**, using only the vendor-independent
`text/html` flavour. Tables are the sharpest case (Excel, Excel for the web), not the whole
case. "Approximate" means the Markdown-expressible subset: headings, paragraphs, emphasis,
strong, strike, code, sub/superscript, links, images, lists (nested, task), block quotes,
code blocks, rules, tables and disclosures. Colours, fonts, layout and scripts are not
carried.

**Constraints**
- The reader is a general HTML-to-Markdown library the clipboard merely *uses*, so a future "import an HTML file" feature (no plan yet, none built here) is a new caller, not a rewrite. See [The reader is not a clipboard feature](#the-reader-is-not-a-clipboard-feature).
- **No special cases for tables, or for the clipboard, except where Excel does not land correctly.** Anything beyond that is technical debt and drift risk. Where the clipboard and the file export disagree, **the file export wins** and the paste output is allowed to be slightly less than ideal. Every exception to this must be named under [Follow-up validation](#follow-up-validation-after-implementation).

## What is on the clipboard

| Flavour | Who offers it | Who takes it |
|---|---|---|
| `text/html` | browsers, Excel (with Office `mso-*` styles and conditional comments), Slack, Google Docs, Word, IDEs | Slack, Excel, Excel for the web, Outlook, browsers |
| `text/plain` | everything | everything |

No Microsoft-only flavour (BIFF, SYLK, `x:` attributes) is read or written. Excel also offers
tab-separated `text/plain`; it is **not** read as a table, because Excel declares its table
as HTML and the paste honours the declared flavour (see [Reading the clipboard](#reading-the-clipboard)).

## Decisions

Settled by the operator unless marked 💡.

| # | Decision | Outcome |
|---|---|---|
| D1 | Paste conversion | **Automatic** for the declared HTML flavour. No separate "Paste as Table" command. |
| D2 | Tables and the existing copy actions | **Reuse the existing copy actions; add none.** The preview already selects a whole table, all or nothing, and `wire_copy_clipboard` already resolves the selection to Markdown source. Table handling is the ordinary reader and emitter; a table-specific rule is allowed only where pasting to or from Excel does not land correctly (listed in the follow-up). |
| D3 | Formula injection into Excel | **No mitigation.** Evaluating cell text is the receiving application's job. |
| D4 | Header row | The first spreadsheet row is the header. |
| D5 | HTML parser | **No new crate.** Reuse the lexer in `renderer/rawhtml/`. A crate is a fallback only if that lexer proves unfit, and then it must be small and permissively licensed (MIT or Apache-2.0, compatible with this project's Apache-2.0). |
| D6 | Reader architecture | A general reader with caller-supplied options; the clipboard is one caller. |
| D7 | Paste as Plain Text bypass | **Not built.** Revisit after the plan is implemented, only if absolutely necessary ([follow-up](#follow-up-validation-after-implementation)). |
| D8 | Images on copy | **Keep the destination as written**, remote or relative, as `<img src>`. A relative path may be pasted into a sibling file on the same machine, so it is not turned into alt text. Never embed the bytes: a data URI is large and often rejected. An image the export could not find still copies as its `<img>`. |
| D9 | **Row fidelity** (the operator's workflow: edit a single-column table in Scribobulate, then paste it over one column of an Excel table about a hundred rows long, overwriting only that column) | **One Markdown table row is one spreadsheet row, always, in order.** The Markdown header row lands as the first spreadsheet row, which lines up with the Excel table's own header row, so row N in the source is row N in the sheet. An empty cell pastes as an empty cell (it overwrites). A cell holding a line break must not spill into a second spreadsheet row; if Excel splits it, that is an allowed Excel landing exception, to be settled by the check in the [follow-up](#follow-up-validation-after-implementation). |
| D10 💡 | **How a paste recognises our own copy.** `is_local` is "this process claimed last", and on macOS it goes false at the next foreground change after any pasteboard write, including our own eager write, so our own copy would then convert through HTML, lossily. | Put a provenance marker in the fragment we publish (`<meta name="generator" content="Scribobulate">`). A paste whose declared HTML carries it reads the plain flavour. It is a declared property of the flavour, not a guess at its shape, and it survives clipboard tools that forward HTML. `is_local` stays only as a cheap first check. Recommend as stated. |

## Possible approaches

### ✅ 1. One document model, a shared HTML emitter, a general reader

`export::ExportDoc` (`Block`, `Inline`, `ListItem`) is already the display-free model
both export sinks consume, and it already owns every decision about what a construct
is. This plan makes it the interchange for the clipboard too:

- **Copy**: Markdown source → `ExportDoc` (existing `export::doc::build`) → **HTML** by the same emitter that renders the export file, minus the presentation steps a fragment does not want. One HTML vocabulary, owned by one emitter.
- **Paste**: clipboard HTML → **`ExportDoc`** by a new general reader → **Markdown source** by a new general Markdown writer. The reader states the inverse of the emitter's vocabulary beside it, so the two cannot drift apart.

Wins because the emitter is not duplicated, the Markdown subset is defined once (the model), and the security rules the export already enforces apply to the clipboard by construction.

### ❌ 2. A second, standalone HTML writer for the clipboard

Duplicates `export/html.rs`'s element choices, escaping and link gating. The DRY violation the operator ruled out.

### ❌ 3. `pulldown_cmark::html::push_html` for copy

A different renderer: blind to superscript, subscript, strike and highlight, to CriticMarkup, and to the link and image gates, and it emits raw HTML verbatim. The export's header explains why it was already rejected there.

### ❌ 4. Tab-separated text in `text/plain` when a table is selected

Changes what Copy means (§1.11, §2.8 promise Markdown source) and breaks pasting the table back as Markdown.

### ❌ 5. Excel's own flavours, or an HTML-parsing crate

Vendor-specific and large (flavours); a heavy dependency tree against POLICY's "no new dependency without justification" (crate). See D5.

### ❌ 6. A clipboard-only reader

Smallest to build, but bakes clipboard assumptions into the parser itself. A later file import would fork it. See D6.

### ❌ 7. Themed HTML first, then strip it with a post-process

Means re-parsing the emitter's own output to remove classes and sprites, a second reader of the same vocabulary that drifts from the emitter. The presentation steps are instead optional stages of the emitter itself (below).

## Recommendation

Approach 1. Build order, each stage shippable and independently tested:

1. **Refactor `export/html.rs`** so structure, presentation and the document shell are separate stages. No behaviour change; every existing export test passes untouched.
2. **Fragment output** from the refactored emitter, and the clipboard flavour publisher.
3. **General reader** (HTML → model) and **Markdown writer** (model → Markdown), pure and display-free.
4. **Clipboard policy** and paste wiring.
5. **Platform seams** and the [follow-up validation](#follow-up-validation-after-implementation).

### The refactor (step 1): a pipeline with optional stages

Today `block_html`, `list_html`, `table_html`, `inlines_html` and `image_html` take a `Page` that carries the theme and sprite URIs, and emit structure and presentation in the same breath. The refactor separates them into one pipeline, in which presentation is optional and applied by the caller:

```
ExportDoc ──► structure emitter ──► [ presentation hooks ] ──► [ document shell ] ──► HTML
              elements, escaping,    classes, ids, sprites,     <html>, <head>,
              link and image gates   chips, band images,        stylesheet
                                     task markers
```

- **Structure emitter** (one walk, always runs): semantic elements, text escaping, the link and image gates, alignment as the `align` attribute. This is the only HTML vocabulary.
- **Presentation hooks** (optional): a small trait the emitter calls at fixed points (open a heading, a list, a task item, a table cell, a claim, an image). A *plain* implementation adds nothing. A *themed* implementation, built from the palette, theme and sprites, supplies what the export file has today. The fragment uses the plain one; the file export uses the themed one.
- **Document shell** (optional, outermost): wrapper, `<head>`, stylesheet. Only the file export applies it.

The fragment and the file therefore run the **same walk**; they differ only in which optional stages are attached. That is the answer to "never a second code path": a second path would be a copy of the walk, whereas attaching or omitting a stage changes nothing about the walk itself.

What the presentation stage owns today (read from `html.rs`), and so what the fragment omits:

| Concern | Themed (file export) | Plain (fragment) |
|---|---|---|
| Wrapper, `<style>`, sprites | yes (shell) | none |
| Heading `id`, alias anchor `<span>`, decorative band `<img>` | yes | none |
| Standalone anchor `<span id>` | yes | none |
| Code block `language-x` class | kept | kept (structural; Slack and others read it) |
| Task list: `task-list` and `task-list-item` classes, sprite or box marker | yes | native `<input type="checkbox" disabled>` only |
| Table cell alignment classes (`a-l`, `a-c`, `a-r`) | yes, in addition to `align` | `align` attribute only |
| Annotation claim chip `<span>` with class and id, and the annotation apparatus | yes | the claimed text only |
| Missing-image `<span>` | yes | the plain `<img>` as written |
| Image | embedded or referenced per document consent | `<img src>` as written (D8) |

Everything not in the table (paragraphs, emphasis, links, lists, quotes, tables, details, rules) is structure and identical in both.

### The reader is not a clipboard feature

The reader (`htmlread`) knows HTML and the model. It knows nothing about clipboards. Everything
that differs between a pasted fragment and a whole file is supplied by the caller through
one options value and read back through one result value:

| Concern | Supplied by the caller (options) | Clipboard caller | Future file-import caller |
|---|---|---|---|
| Input | `&str` of UTF-8 text. Decoding bytes (BOM, `<meta charset>`, legacy encodings) belongs to the caller | text from the clipboard, already UTF-8 | its own decode step, after the shared admission check and async document I/O |
| Resource caps | byte, node and nesting-depth limits | clipboard caps from `limits.rs` | document-size caps from `limits.rs` |
| Link and image destinations | the scheme gate, always. Relative destinations are kept as written; the reader does not resolve them | kept (the paste may go into a file whose sibling the link names) | kept; rebasing onto the new file's folder, if wanted, is the importer's job after the read |
| Document shell | whether `<head>`, `<title>` and `<body>` are meaningful | take the body or the fragment; ignore the head | use `<title>` for the document title, honour `<body>` |
| Heading ids and anchors | keep or drop | drop | keep, so in-document links survive |

The result carries the model, an optional title, and **diagnostics**: counts of what was
dropped and why (scripts, unsupported elements, unsafe destinations, a cap hit). The
clipboard uses the cap diagnostic for its status notice; an importer could show the rest.

What stays in the clipboard caller: choosing which declared flavour to read, the rule for a
clipboard this process owns, the code-block caret rule, and the choice of caps. These decide
*whether* to read, not *how*.

Two obligations keep this honest, since nothing builds the importer to prove it:
- The reader's unit tests run **both option sets** (a fragment, and a whole document with doctype, head, title, comments and relative links).
- The reader module names no clipboard, window or GTK type, enforced the way `export/` is (display-free, inside the coverage gate).

No importer UI, action, file association or command is part of this plan.

### Reading the clipboard

**The declared flavour is honoured. The content is never sniffed to guess a different one.**
On paste:

1. **The caret is inside a fenced code block**: paste the plain flavour.
2. **The clipboard is our own copy**: paste the plain flavour. Scribobulate-to-Scribobulate paste is exact Markdown source, and plain-text paste between buffers is untouched. "Our own" is declared by the copy itself, not inferred from the clipboard's owner (D10), because `gdk::Clipboard::is_local` is unreliable on macOS (see [Platform findings](#platform-findings)).
3. **`text/html` is offered**: read it and insert the Markdown.
4. **Otherwise** (plain text only): paste exactly as today. Tabs, pipes or anything else in the text change nothing.

**Synergy and similar tools** (one clipboard shared across machines) need nothing special. The marker of D10 travels inside the declared HTML flavour, so it survives a tool that forwards HTML; a tool that drops it leaves a foreign clipboard whose declared flavours are honoured by rules 3 and 4. A Scribobulate copy carried across such a tool and pasted back is then correct, if less exact than a local paste.

Consequence worth knowing: an application that declares HTML for what is really code (some IDEs and terminals) converts. That is the price of not guessing, and the reason the operator may need the bypass in D7.

### Reading HTML: the lexer is already here

`renderer/rawhtml/lex.rs` lexes a fragment once into tags and text runs, treats `<script>`, `<style>`, `<iframe>` and siblings as opaque (their content never reaches a consumer) and passes comments and doctypes through as non-elements. Its `RawTag` already carries the lowercased text, and `tags::attributes` parses attributes. The reader sits on this lexer instead of adding a tokenizer, and builds a small element tree with a **tag-to-construct table of its own**.

That table is **not** `RENDERED_HTML_ELEMENTS`. The allowlist answers "which raw HTML in a *document* is rendered"; it must not widen (its header says so). The reader's table answers "which HTML maps to Markdown". The shared part is the posture, not the list:

- Sanitisation by omission: an element absent from the table contributes its text children and nothing else; opaque elements contribute nothing at all.
- Only attributes the reader explicitly reads have any effect: `href`, `src`, `alt`, `title`, `colspan`, `rowspan`, `align`, `start`, `open`, `checked`, `id`, and the style properties below.
- Every link and image destination passes the same gate the export uses (`links::is_exportable_href`, which admits allowed external schemes and positively relative references). `javascript:`, `data:` and `file:` destinations are dropped, leaving the text. Nothing is ever fetched.
- Input limits ([POLICY](POLICY.md) § Input limits): a byte cap, a node cap and a nesting-depth cap, passed in by the caller and owned by `limits.rs`. Exceeding one stops the read and reports it in the diagnostics; the clipboard then pastes the plain flavour with a status notice.

**Style subset.** Real sources express emphasis in `style`, not tags, so the reader reads exactly these properties and no others: `font-weight`, `font-style`, `text-decoration: line-through`, `text-align` (table columns), `white-space: pre` (code). Google Docs wraps everything in a `<b style="font-weight:normal">`, which must not make the paste bold; this is why `font-weight` is read.

**Tables.** All `<table>` elements are converted. `colspan` and `rowspan` expand to empty cells so columns stay aligned; fully empty trailing rows and columns are dropped; Office conditional comments and fragment markers fall out as non-elements. The first row is the header (D4). Alignment comes only from an explicit `align` or `text-align`. A table has any number of columns: **a one-column table is an ordinary table**, and D9 states what a column must keep.

### Writing Markdown from the model

A general serializer, the inverse of `export::doc::build`, free of clipboard knowledge. It runs **only on the HTML path**; a plain-text paste never touches it. Text from the web is not Markdown and must not become Markdown by accident, so it escapes `*`, `_`, `` ` ``, `[`, `]`, `\`, `<`, and line-leading `#`, `>`, `-`, `+`, digits followed by `.`; pipes inside table cells; and **CriticMarkup openers** (`{++`, `{--`, `{~~`, `{==`, `{>>`), so converted web text is never read as a review annotation. Line endings follow the document, never the source. A block is separated from surrounding text by blank lines so it parses as one.

### Publishing on copy

`clipboard.rs` publishes `text/plain` exactly as today plus `text/html` from the fragment output, from one provider, so both come from the same selection. The selection is first resolved to Markdown source, as today, by the editor and by `preview::interactions::wire_copy_clipboard`; the fragment is built from that source. The Markdown flavour is byte-for-byte unchanged.

**Copying a table over one spreadsheet column (D9).** A one-column table is `<table>` with one `<th>` and the body's `<td>` cells, one `<tr>` per Markdown row. Pasted at a selected cell in a multi-column sheet, a spreadsheet writes exactly that rectangle, one column wide and as many rows tall as the table, from the selected cell down, and leaves its neighbouring columns alone. The header cell is the first row written; pasted over the Excel table's header cell it lines the rows up. The risk to this workflow is anything that makes one Markdown row occupy more or fewer spreadsheet rows: a `<br>` or a paragraph inside a cell, which the Markdown writer emits for a cell's line break. The follow-up check settles whether Excel keeps such a cell in one row; if it does not, the fix is the one allowed Excel exception (a vendor hint on the line break, applied only where the standard markup does not land) and is recorded as such. The reverse works the same way: a copied single column arrives as Excel's HTML table with one column and becomes a one-column Markdown table.

## Architecture

- **New**: `src/htmlread/` (display-free, no GTK; added to `scripts/coverage.scope`). The general reader: options in, `ExportDoc` plus title plus diagnostics out. Holds the tag table, the style subset, table expansion and the limits it is handed. Names no clipboard type.
- **New**: `src/mdwrite/` (display-free). `ExportDoc` → Markdown source, with the escaping above. Names no clipboard type.
- **New**: `src/htmlclip.rs` (display-free). The clipboard *policy* only: the four rules in [Reading the clipboard](#reading-the-clipboard), the clipboard options handed to `htmlread`. Output: Markdown to insert, or "use the plain flavour".
- **Changed**: `src/export/html.rs` is split into the structure emitter, a presentation trait with a plain and a themed implementation, and the document shell. Its responsibility is unchanged; its internals gain two seams. The file export attaches the themed hooks and the shell; the fragment attaches neither.
- **Changed**: `src/renderer/rawhtml/` — visibility of what the reader needs (`RawTag`, `tags::attributes`) only, if not already reachable. No change to the allowlist or to any existing consumer.
- **Changed**: `src/clipboard.rs` grows from the application's one writer of clipboard *text* to its one writer of text **plus HTML**, and gains the paste-side read and the call into `htmlclip`.
- **Changed**: `src/window/editoractions.rs` and the editor's `paste-clipboard` handling (the signal Ctrl+V and every surface already go through, TDD 9.37): consult `htmlclip`, insert as one undo step, otherwise fall through to today's insert.
- **Changed**: `src/preview/interactions.rs` (`wire_copy_clipboard`) and the editor copy path: publish both flavours. No new action.
- **Changed**: `src/limits.rs` — the clipboard's byte, node and depth caps.
- **Platform seams**, from [Platform findings](#platform-findings):
  - **macOS**: GDK has no `text/html` serializer, so the provider offers the bytes itself under the exact mime `text/html`. `src/platform/mac/pasteboard.rs` (the eager write that exists for GTK 4.22's promise spin) must write `public.html` in the **same** `clearContents` as the string, or its clear throws the HTML away. Because the spin is fixed in 4.24, the seam is only needed while 4.22 is supported; it stays until that floor moves.
  - **Linux** (X11, Wayland): none. `text/html` is offered and received as its own mime type, unconverted.
  - **Windows**: a seam in both directions. Out: wrap the fragment in the CF_HTML offset header and set it on the `HTML Format` clipboard format. In: read `HTML Format` and slice the bytes between `StartFragment` and `EndFragment`. GDK bridges neither. It lives under `src/platform/windows/`, feeding the same `htmlclip` as every other platform.
- **Retired**: nothing.
- **Also owed** ([POLICY](POLICY.md), [CAM](CAM.md)): the Document Rendering CAM (a new sink must show what the preview shows), new [TDD](TDD.md) sections with `tests/MANUAL-TEST.md` in the same change, a [TECH](TECH.md) entry, `sdd/system-overview.svg`, the Windows and macOS checks the platform table requires, and a MINOR version bump (behaviour users will notice).

Flow, paste: `paste-clipboard` → synchronous format check → async read → `htmlclip` decides, calling `htmlread` then `mdwrite` → insert, or fall back. Flow, copy: selection → Markdown source → `export::doc::build` → emitter (plain hooks) → `clipboard.rs` publishes both.

## Proposed TDD Rubrics

Ratified when the plan is completed; they move into [TDD](TDD.md) as the behaviour is built. The reader's file-shaped readiness is an architectural obligation, tested as unit tests, not a rubric: no importer behaviour exists to specify.

### Pasting structured content converts it to Markdown
- **Given** the clipboard declares HTML with structure Markdown can express (headings, emphasis, links, lists, tables, quotes, code)
- **When** the reader pastes into the editor outside a fenced code block
- **Then** the Markdown equivalent is inserted at the caret as one undo step, separated from surrounding text so it parses as intended

### Pasting a spreadsheet table of any shape
- **Given** the clipboard holds a table range copied from a spreadsheet, of any number of rows and columns, including a single column
- **When** the reader pastes
- **Then** a Markdown table appears with the spreadsheet's first row as its header and every cell's text in its own column

### A cell's contents never break the table
- **Given** a pasted table whose cells contain pipes, line breaks, empty values or merged ranges
- **When** the paste is converted
- **Then** every row has the same number of columns and each cell's text stays in the column it came from

### Converted web text never becomes Markdown or review markup by accident
- **Given** pasted HTML whose text contains Markdown or annotation syntax characters
- **When** it is converted and inserted
- **Then** the document renders that text literally, and no annotation is created

### Plain-text paste is untouched
- **Given** a clipboard that declares only plain text, whatever the text looks like (including tab-separated columns or Markdown syntax), or the caret is inside a fenced code block
- **When** the reader pastes
- **Then** the text is inserted exactly as it is today, including between Scribobulate's own buffers

### Content copied from this application pastes back unchanged
- **Given** text copied from this application
- **When** it is pasted into this application
- **Then** exactly the copied Markdown source is inserted

### Unsafe or oversized clipboard content
- **Given** clipboard HTML that is oversized, deeply nested, malformed, or carries scripts or unsafe link and image destinations
- **When** the reader pastes
- **Then** the application stays responsive, runs and fetches nothing, no unsafe destination reaches the document, and an oversized payload falls back to plain text with a status notice

### Relative links and images survive a paste
- **Given** pasted HTML whose links and images use relative destinations
- **When** it is converted
- **Then** the destinations are kept as written

### Copying to other applications carries structure
- **Given** a selection in the editor or the preview, including a whole table
- **When** the reader copies it and pastes into an application that reads HTML (a chat client, a spreadsheet, a mail client)
- **Then** headings, emphasis, links, lists, quotes, code and tables arrive as formatted content, each table cell in its own spreadsheet cell
- **And** pasting the same copy into a plain-text application yields the Markdown source, as today

### A table copies over one spreadsheet column, row for row
- **Given** a table of any shape, including a single column of about a hundred rows, copied from the document
- **When** it is pasted into a spreadsheet at a chosen cell
- **Then** it fills only its own columns from that cell down, one spreadsheet row per table row in order (the header row first, an empty cell overwriting with empty), leaving neighbouring columns as they were
- **And** a cell containing a line break stays within its one row

### Copied HTML carries what the reader sees
- **Given** a selection containing annotations, task items or images
- **When** it is copied as HTML
- **Then** annotations contribute their claimed text only, task items show their checked state, images keep their destination as written

### A table survives a round trip
- **Given** a table copied from the document and pasted into a spreadsheet
- **When** it is copied back from the spreadsheet and pasted into the editor
- **Then** the resulting table has the same cells as the original

### The export is unchanged by the refactor
- **Given** any document
- **When** it is exported to HTML or PDF
- **Then** the output is identical to what it was before the emitter was split into stages

## Follow-up validation (after implementation)

Run once the plan is built, on real hardware, with the operator or a browser-capable seat (this seat has no tool that drives a browser or Excel). Each item either passes or becomes a recorded finding.

1. **D7 revisited.** Paste from an IDE, a terminal and a code-hosting page. If any declared-HTML source is mangled badly enough to be a recurring annoyance, decide on the Paste as Plain Text bypass then, with the examples in hand.
2. **Spreadsheet matrix**, both directions: Excel desktop (macOS and Windows) and Excel for the web, with a one-column table into one column of a wide sheet, a multi-column table, a single column of about a hundred rows pasted over one column of an existing Excel table (D9: row N lands in row N, a cell with a line break stays in one row, empty cells overwrite), a lone copied cell, merged cells, a header-only table and a very wide table.
3. **Slack**: a whole table from the preview into a DM, then a list, a code block and a link.
4. **Round trip** through each of the above, compared cell for cell.
5. **Synergy** (or another clipboard-sharing tool): a copy on one machine pasted on another, both directions. The criterion is correctness only (no corruption, no hang), not exactness.
6. **DRY audit.** List every place the clipboard output differs from the file export. Expected: only what the presentation stage owns. Any other difference is either removed or recorded here as an allowed Excel landing exception with the evidence; none is accepted on convenience.
7. **Platform seams, measured.** The items [Platform findings](#platform-findings) marks as source-read only: that Excel and Slack ask for `public.html` and paste it unaltered; the Win32 CF_HTML round trip against Excel; that our own eager write makes `is_local` go false at the next foreground change, and that the D10 marker prevents the lossy paste; and that clipboard-history tools reading within a second leave the process healthy.
8. **Footprint** ([POLICY](POLICY.md) § Footprint verification): VRAM and memory on a release build, including a paste at the byte cap.
9. **Export regression**: HTML and PDF export of the existing fixture documents are byte-identical to before the refactor.

## Platform findings

Researcher report on GTK 4.22.4 and 4.24.1 (Linux seat, source-read; no Quartz, Win32 or Excel run there), plus one probe on this Mac.

| Backend | Finding |
|---|---|
| macOS | Read: `get_formats()` lists `text/html` only when the UTI maps to that mime. **Measured on this Mac** (`UTType` API, macOS 26): `text/html` ↔ `public.html`; `text/html;charset=utf-8` maps to a dynamic type, so the provider must offer exactly `text/html`. Write: GDK serializes strings only, so the provider offers HTML bytes itself; they are written unaltered, as a lazy promise. Reading by Excel and Slack: not measured. |
| macOS spin | Fixed in 4.24.1 (the promise is served on a private main context); present in 4.22.4. The eager seam stays for 4.22 and must carry `public.html` too. |
| Windows | `HTML Format` is registered but neither parsed nor produced; `text/html` offered from GTK is written as a format literally named `text/html`, which Excel does not read. Both directions need our seam (above). Identical in 4.22.4 and 4.24.1. |
| `is_local` | Means "this process claimed last". Quartz notices foreign writes only on a foreground change; our own eager write counts as foreign then. Win32 notices a foreign owner at once. Hence D10. |
| Linux | No conversion in X11 or Wayland; nothing to add. |
| Excel and `<br>` in a cell | Not verified anywhere. Reports say Excel desktop turns a `<br>` inside a `<td>` into a new row, and that `mso-data-placement:same-cell` on the `<br>` keeps it in one cell; that property is Excel-specific and a browser sanitizer on the web path may strip it. No vendor-neutral markup is known. Matters to D9; settled by follow-up item 2. |

## Open verification before the build

- **The model's `span` fields** on `Inline::Text` and `Inline::Code` are source offsets used by claim placement. The reader has no source; confirm an empty sentinel is harmless to the Markdown writer and the emitter, or whether the model needs the offsets made optional.
- **The `rawhtml` lexer on a whole HTML document** (doctype, `<html>`, `<head>`, `<body>`, Office conditional comments, `<!--StartFragment-->`): it was written for a raw-HTML event inside Markdown. One check serves both the clipboard and a future file import.

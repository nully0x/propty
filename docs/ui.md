# UI

The UI is a Svelte 5 single-page app in `ui/`. This document is the reference
for how it is built and how it looks. Use it when you add a page or a
component, so the new part matches the rest.

## Stack

- Svelte 5 with runes (`$state`, `$derived`, `$props`, snippets).
- Plain CSS in `ui/src/app.css`. There is no CSS framework and no Tailwind.
- Fonts are self-hosted through `@fontsource`: IBM Plex Sans (400, 500, 600,
  700) and IBM Plex Mono (400). No font comes from a CDN.
- Two icons: the brand mark in `ui/src/lib/ui/Mark.svelte` and the lock in
  `ui/src/lib/ui/Lock.svelte` for verified ledger entries. There is no icon
  set. Add one when a page needs more than a few icons.

## Pages and routes

`ui/src/lib/router.ts` maps a path to a page. `ui/src/App.svelte` is the
shell: the top bar, then one page.

| Path       | Page                      | `ui/src/pages/`        | Shown when                |
| ---------- | ------------------------- | ---------------------- | ------------------------- |
| `/`        | Workspaces, or a welcome  | `Home.svelte`          | always                   |
| `/signup`  | Create your account       | `SignUp.svelte`        | always                   |
| `/login`   | Sign in                   | `Login.svelte`         | always                   |
| `/accept`  | Accept an invitation      | `AcceptInvite.svelte`  | `?token=` in the link    |
| `/account` | Profile, theme, workspaces | `Account.svelte`      | signed in                |
| `/workspaces/{id}/projects` | The projects of a workspace | `Projects.svelte` | the workspace owner or a project-scoped member |
| `/projects/{id}` | One project: overview, milestones, site feed, ledger | `Project.svelte` | the workspace owner or a project-scoped member |

Sign-up creates a personal workspace where the creator is the
`workspace_admin`; their chosen developer/client preference becomes the
workspace `owner_role`. The owner sees **New project**; invitations are
created from the project page, scoped to that project. There is no
workspace-level invite form on Home. An invited project developer or client
sees only their invited projects and no **New project** button.

The new-project form uses a currency select (NGN default, then USD, GBP,
EUR, GHS, KES, ZAR). Currency is read-only on the project edit form.

The Assets portfolio has **Import CSV** for workspace owners and clients:
it previews row counts and row errors from the stored upload, can commit
with invalid rows skipped when requested, and lists import history with a
download link to the original file.

Completed projects show **Hand Over to Asset Vault** on Overview when the
caller can hand over; after handover the button becomes a **View in Asset
Vault** link. The asset portfolio uses cards with status and source badges
(**From Build** / **External**). Asset detail has Overview with a link to
the source project and its ledger, Document Vault with category/expiry/
tenant-visibility controls, and Team & Access for asset-scoped invitations.

On a project page the owner and project developer/client see **Edit
details** and the status form. The project overview has **Invite to this
project** with pending invitations, a role selector, and a share link; an
owner can invite a developer or client, a developer can invite the client
counterpart, and a client can invite the developer counterpart. Only a developer (including a developer
owner) sees **Add milestone**, milestone edit/move controls, the site update
form, and attachment delete controls; the ledger controls stay available to
both developer and client roles.

Every other path shows the home page. The server serves the entry page for
every path that is not an asset, so a deep link works after a reload. A
link with `data-nav` stays inside the app; the shell handles the click.

## Shell

```
┌──────────────────────────────────────────────────────────┐
│ brand            Home   Account   you@example.com  Sign out │  .bar
├──────────────────────────────────────────────────────────┤
│ Page title                                      .page-head │
│ One sentence that says what the page is for.               │
│                                                          │
│ ┌ a panel ─────────────────────────────────────────────┐ │  .card
│ │ Section title                                         │ │
│ │ content                                               │ │
│ └───────────────────────────────────────────────────────┘ │
└──────────────────────────────────────────────────────────┘
```

- `main` holds the page. Its width is `--content`.
- Add `narrow` to `main` for a settings page. The Account page uses it.
- Add `auth` to `main` for a centered card. Sign-in, sign-up, and accept
  use it.
- A page starts with `.page-head`: one `h1` and one `.muted` sentence. A
  page in a centered card starts with the `h1` inside the card.

## Theme

One set of tokens serves both themes. Each color token uses the CSS function
`light-dark()`, which gives the light value or the dark value.

The user picks the theme on the Account page: System (the default), Light, or
Dark.

- `ui/src/lib/theme.svelte.ts` keeps the choice and writes `data-theme` on
  `<html>`. System removes the attribute. The choice is stored in
  `localStorage` under `propty-theme`.
- `ui/index.html` holds a small script that applies the stored choice before
  the app loads. Without it, a page would flash in the wrong theme.
- `:root` sets `color-scheme: light dark`, so the theme follows the device.
  `[data-theme='light']` and `[data-theme='dark']` fix one theme.

The choice lives in the browser, not on the account. The API has no
preference endpoint.

## Tokens

Change a token in `ui/src/app.css`. Do not write a color or a font in a
component.

### Color

| Token          | Light                       | Dark                       | Used for                          |
| -------------- | --------------------------- | -------------------------- | --------------------------------- |
| `--paper`      | `#f5f6f4`                   | `#0f1615`                  | page background                   |
| `--sheet`      | `#ffffff`                   | `#172220`                 | panels, the bar, inputs, buttons  |
| `--sheet-dim`  | `#f7f8f6`                   | `#1b2826`                 | hover, quiet zones                |
| `--ink`        | `#132321`                   | `#e3eae7`                  | text                              |
| `--slate`      | `#5a6b68`                   | `#9fb0ab`                  | secondary text, table headers     |
| `--faint`      | `#8fa39d`                   | `#6c7d78`                  | placeholders, disabled text       |
| `--line`       | `#e2e6e3`                   | `#263330`                  | panel borders, dividers, row lines |
| `--line-strong`| `#b9c4bf`                   | `#4f625d`                  | input and button borders          |
| `--patina`     | `#1f7a6d`                   | `#4fb3a3`                  | primary button, focus, links      |
| `--patina-deep`| `#0f4c44`                   | `#7ccbbe`                  | link text, button hover           |
| `--on-patina`  | `#ffffff`                   | `#0f1615`                  | text on the primary button        |
| `--patina-wash`| `#e6f1ee`                   | `#15302c`                  | info alert                        |
| `--brick`      | `#a8432f`                   | `#e8806c`                  | errors, revoke                    |
| `--brick-wash` | `#f7e9e5`                   | `#3a1f19`                  | error alert                       |
| `--brass`      | `#8a6a1f`                   | `#d4b25a`                  | the "on hold" badge border        |
| `--brass-wash` | `#f6efd9`                   | `#3a3119`                  | the "on hold" badge               |

`--patina` is the only accent. A view has one primary button.
- On the project page a client sees no milestone or site-feed form. The
  server answers 403 to a reporting write; the page does not offer one.

### Type

| Token         | Size        | Used for                         |
| ------------- | ----------- | -------------------------------- |
| `--text-xs`   | 0.75rem     | reserved                         |
| `--text-sm`   | 0.875rem    | labels, hints, tables, alerts    |
| `--text-base` | 1rem        | body, inputs, buttons            |
| `--text-lg`   | 1.125rem    | `h3`                             |
| `--text-xl`   | 1.25rem     | `h2`                             |
| `--text-2xl`  | 1.5rem      | `h1`                             |

One family, IBM Plex Sans, in weight 600 for headings and 500 for labels and
buttons. The mono face is for a value that a person copies, such as a link
with a token. Numbers are tabular on the whole page, so amounts align in a
table.

### Space, shape, depth, motion

| Token             | Value                          |
| ----------------- | ------------------------------ |
| `--s-1` to `--s-8`| 4, 8, 12, 16, 24, 32, 48, 64px |
| `--radius`        | 8px, panels                    |
| `--radius-control`| 6px, inputs and buttons        |
| `--shadow`        | one subtle shadow, panels only |
| `--ease`          | 150ms, for a change the user caused |

A transition is for an answer to an action: hover, focus, a copy button that
changes its label. Do not animate an entrance.

## Components

`ui/src/lib/ui/` holds four components.

### `Button`

```svelte
<Button type="submit" variant="primary" block disabled={busy}>Sign up</Button>
<Button size="small" onclick={leave}>Sign out</Button>
```

| Prop      | Values                                       | Default      |
| --------- | -------------------------------------------- | ------------ |
| `variant` | `primary`, `secondary`, `danger`, `quiet`    | `secondary`  |
| `size`    | `default`, `small`                           | `default`    |
| `type`    | `button`, `submit`                           | `button`     |
| `block`   | `true` fills the width of the form           | `false`      |

Use `primary` once per view, for the action the page is for. Use `danger`
for an action that destroys, such as Revoke. Use `quiet` for an action at the
edge of a view, such as Sign out in the bar.

The label says what happens: "Sign up", "Invite", "Copy link". The label
keeps the same words through the flow.

### `Field`

```svelte
<Field label="Email">
  {#snippet children(id)}
    <input {id} type="email" bind:value={email} required />
  {/snippet}
</Field>
```

`Field` renders a real `<label>` and passes its `id` to the snippet. Give
that `id` to the input, so the label and the input are connected. Every input
is inside a `Field`. Use `{#snippet children(id)}` for the content. An
inline arrow that returns an element does not pass the type check.

`error` shows a message under the input.

### `Notice`

```svelte
<Notice message={error} />
<Notice message={saved} tone="info" />
```

`message` is `string | null`. Nothing renders for `null`. The `error` tone
has `role="alert"`. The `info` tone has `role="status"`. Show the message
from the server. Do not write a new one.

### `Mark`

The brand mark. Use it once, in the bar.

### `Lock`

The small lock inside a verified ledger badge. It uses `currentColor`.

## Primitives

These are classes in `ui/src/app.css`. Use them in the markup of a page.

| Class          | Purpose                                                    |
| -------------- | ---------------------------------------------------------- |
| `.page-head`   | the `h1` of a page and one `.muted` sentence               |
| `.card`        | a panel with a title and content                           |
| `.card-head`   | the title row of a card: a title and a note at the right   |
| `.auth-card`   | a `.card` that is centered and narrow, for a sign-in form  |
| `.stack`       | a vertical group with a fixed gap                          |
| `.divider`     | a light line between two parts of a card                   |
| `.dl`          | label and value rows, for a profile                        |
| `.empty`       | an empty state: what is missing and what to do             |
| `.muted`       | a secondary sentence                                       |
| `.form-row`    | a form whose fields sit in a row and wrap on a narrow screen |
| `.choice`      | a radio group with a legend                                |
| `.table-wrap`  | a box that lets a `.table` scroll sideways on a phone      |
| `.table`       | a table with light row dividers and muted headers          |
| `.token`       | a value to copy once, with a Copy button                   |
| `.alert`       | a message bar; add `.alert-error` or `.alert-info`         |
| `.btn-block`   | makes a button fill the width                              |
| `.sr-only`     | text for a screen reader only                              |
| `.row`         | a line with space between its ends: a title and a badge, or two buttons |
| `.actions`     | buttons that belong to one item and wrap together              |
| `.badge`       | a status pill; add `.badge-in_progress`, `.badge-completed`, `.badge-on_hold`, or `.badge-archived` for projects and milestones, or `.badge-pending`, `.badge-verified`, `.badge-disputed`, `.badge-voided` for ledger entries |
| `.tabs` / `.tab` | a tab list; the selected tab has `aria-selected="true"`    |
| `.grid`        | a list of cards that wraps from one to three across        |
| `.project`     | a `.card` that is a link, for the project list            |
| `.progress`    | a progress bar with one `span` whose `width` is a percentage |
| `.budget-summary` | the budget rollup card at the top of a project page |
| `.kpi-grid` / `.kpi` | four KPI cells; use `.kpi-label`, `.kpi-value`, and `.kpi-note` inside, with `.kpi-verified`, `.kpi-pending`, or `.kpi-negative` on a value |
| `.budget-bar`  | the segmented funding bar; two spans use `.budget-bar-verified` and `.budget-bar-pending` |
| `.budget-panel` | the milestone budget table and export controls inside the ledger tab |
| `.export-controls` / `.export-toggle` | the include-voided checkbox and export buttons |
| `.budget-table` / `.num` | the milestone budget table; right-align and monospace amounts with `.num` |
| `.milestones` / `.milestone` | an ordered list of milestone rows with a number |
| `.post`        | the form that posts a site update, inside a card           |
| `.timeline` / `.entry` | the site feed: a line on the left, one entry per update |
| `.thumbs` / `.thumb` | inline photos of an update, square and cropped      |
| `.pills` / `.pill` | filter pills; the active pill has `aria-pressed="true"` |
| `.ledger-list` / `.ledger-item` | the ledger entries in a card |
| `.audit`       | the chronological event list inside a transaction drawer |
| `.drawer-backdrop` / `.drawer` | the overlay and right-side drawer of a transaction detail |
| `.proof-preview` | the inline receipt image inside the drawer        |
| `.badge-active`, `.badge-vacant`, `.badge-occupied`, `.badge-maintenance`, `.badge-archived`, `.badge-source` | asset status and source badges |
| `.vault-list` / `.vault-item` | vault documents inside an asset card |

### Audit reports

`ui/src/lib/audit.ts` owns the CSV and PDF report templates. It takes the
structured audit pack from `GET /api/v1/ledger/projects/{id}/audit-pack`
and builds the files in the browser:

- `buildAuditCsv(pack)` writes the RFC-4180 rows: Date, Reference,
  Direction, Milestone, Description, Amount, Currency, Status, Created By,
  Verified By, Verified At, Dispute Reason.
- `buildAuditPdf(pack, theme)` lays out the header block, executive
  summary, milestone table, chronological ledger table with maker/checker
  names and status badges, and the footer disclaimer.
- `auditFilename(pack, 'csv' | 'pdf')` builds
  `propty-audit-<project-slug>-<YYYY-MM-DD>.<ext>`.
- `reportThemeFromCss()` reads the light-theme design tokens from
  `app.css` (`--ink`, `--slate`, `--line`, `--sheet`, `--patina`,
  `--brass`, `--brick`). The PDF report follows the UI tokens instead of
  carrying its own palette. The PDF uses standard Helvetica base fonts.

The backend exposes no file renderer; changing report design or column
layout is a UI change alone.

### Example: a page

```svelte
<div class="page-head">
  <h1>Workspaces</h1>
  <p class="muted">Invite people to work with you.</p>
</div>

<section class="card">
  <div class="card-head">
    <div>
      <h2>{workspace.name}</h2>
      <p class="muted">Your role: {workspace.role}</p>
    </div>
  </div>
  <div class="table-wrap">
    <table class="table">
      <thead>
        <tr><th scope="col">Email</th><th scope="col">Role</th></tr>
      </thead>
      <tbody>
        {#each rows as row (row.id)}
          <tr><td>{row.email}</td><td>{row.role}</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
</section>
```

## Rules

- Use the components and the classes in this document. Do not add a color,
  a font, or a shadow outside `ui/src/app.css`.
- One `h1` per page.
- Every input is inside a `Field`.
- One primary button per view.
- A failure shows the message from the server in a `Notice`.
- Sentence case for every label, title, and button. No all-caps labels.
- A page with no data shows an `.empty` state that says what to do.
- An empty state, an error, and a success each use the words of the action:
  "Invite", "Invited", "The invitation was not sent."

## Accessibility floor

- Labels are connected to inputs through `Field`.
- Keyboard focus is visible: a 2px `--patina` outline on links and buttons,
  and a border plus a soft ring on inputs.
- Text contrast is 4.5 or above for every pair in both themes.
- `prefers-reduced-motion` stops every transition.
- The layout works down to 390px wide. A table scrolls inside
  `.table-wrap`.
- A column with only a button has an `.sr-only` header.

## Verify

```bash
nix develop -c just ui-check     # svelte-check and tsc
nix develop -c just ui-test      # vitest
```

Then look at the page in a browser, in both themes and on a phone width:

```bash
agent-browser --engine firefox --session ui open http://127.0.0.1:5173/account
agent-browser --session ui set viewport 1280 800
agent-browser --session ui set media dark
agent-browser --session ui screenshot /tmp/account-dark.png
agent-browser --session ui set viewport 390 844
agent-browser --session ui screenshot /tmp/account-phone.png
agent-browser --session ui close
```

Read the screenshots. A check that passes does not show a broken layout.

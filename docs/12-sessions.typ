#import "lib.typ": *

= Operations, sessions, API and MCP <sessions>

Status: `zap_session::ops` has structured operations with write-back and the journal of transactions with
proposals, rebase and undo per participant; `zap_session::merge` merges on the syntax tree; the
editor server writes through to disk and takes the file system and Git in as participants. Participants have
tokens with rights and agents only propose (@security); the interfaces are generated from the query and the
command registry (@apisurface). Where the code differs from this chapter, the section says so.

== Participants <participants>

Everyone who changes or watches a session is a *participant*. The type is defined once, in `zap-protocol`:

```rust
pub struct Participant {
    pub id: ParticipantId,       // "charlie", "claude", "disk", "cli", "git"
    pub kind: ParticipantKind,   // Human | Agent | Disk | Cli | Git
    pub rights: Rights,          // read | propose | write; path scopes, operation groups, expiry (@security)
    pub presence: Presence,      // selection, and the view or file in front: ephemeral, never stored
}
```

- *Humans* join through the UI (the desktop in process, the web client over WebSocket). *Agents* join through
  MCP or HTTP with their own token, or through their own worktree (@agentsession). *`disk`* is the file system
  of the session's working tree (@nextfs). *`cli`* is a `zap` command attached to the running server. *`git`*
  is a change of `HEAD` reported by the `Vcs` port (checkout, pull, merge).
- Any number of humans write at once. Whoever joins without the right to write, or asks only to look, views.
- Transactions, presence, proposals, undo histories and tokens refer to a participant id. There is no second
  notion of "user", "client" or "peer".
- A process that writes the main working tree directly (an editor, `sed`, a shell agent without a worktree) is
  `disk`: whoever can write the project folder acts with the rights of its owner.

== Transactions and the journal <transactions>

Every change, whoever makes it, enters the session as a *transaction*. Structured operations (UI, MCP, HTTP,
CLI, code actions of the language server) are translated into the smallest text change by `zap_session::ops`; changes
on disk arrive as `edit_text` of `disk` (or of an agent's worktree) and are classified afterwards. There is one
journal per session, whoever wrote:

```rust
pub struct Transaction {
    pub author: ParticipantId,   // @participants
    pub base: Rev,               // journal revision it was made against
    pub ops: Vec<Op>,            // structured operations and EditText { file, range, text }
    pub state: TxState,          // Proposed | Committed | Rejected | Superseded
    pub intent: Option<Text>,    // "add decoupling cap": history entry and suggested commit message
}
```

#table(
  columns: (auto, 1fr),
  [Group], [Operations],
  [Circuit], [`add_instance`, `remove_instance`, `set_param`, `connect`, `disconnect`, `rename`,
    `extract_component`],
  [Facts], [`set_argument` (one operation for every std call: `place`, `zone`, `track`, `label`, `require`,
    .., @smallgrammar), `add_fact`, `remove_fact`, `set_track_path`],
  [Order], [`set_context` (entries of the context in force: fab, quantity, stages; the command `design.order`)],
  [Project], [`add_dependency`, `resolve` (renew the lock), `select_context`],
  [Annotation], [`note`, `todo`, closing a todo],
  [Text], [`edit_text` (free change to the source; the core classifies it afterwards)],
)

Rules:

- *Operations* are addressed through paths and statement keys (@stmtkeys), checkable before execution (a dry
  run returns the findings it would trigger) and reversible. A transaction bundles them: "add a decoupling
  capacitor" is one transaction of five operations and one undo step.
- *Multi-file.* A transaction may touch several files (a module and its `.pcb.zap`). It commits or fails as a
  whole and is written to disk as one group (@nextfs).
- *Rebase.* A transaction made against an older revision is rebased on the current tree by statement key (@stmtkeys);
  conflicts follow @mergemodel.
- *Unparseable files.* While a file does not parse (half-written, conflict markers), semantic operations on
  that file are frozen and only `edit_text` applies; other files are unaffected. Pending transactions on that
  file become proposals of their authors and re-apply once it parses again.
- *One mechanism for everything that writes.* Write-through flushes committed transactions to disk (@nextfs);
  accepting a proposal commits it; `zap merge` rebases one branch's changes onto the other's (@gitmerge);
  lifting an import is a transaction (@interop); a running drag is a preview that becomes one transaction
  when it ends.

Built in `crates/session/zap-session/src/ops/journal.rs`; the types are in `zap_protocol::transaction`. Where the
code is narrower or more exact than the rules above:

- The journal keeps the last 4096 transactions of the running server; a base older than that is `session.stale`.
- An operation is translated on the current state and compared, property by property, with what others changed
  since its base. Without a base it is about the current state and never conflicts.
- Typing in the code view (`EditText.live`) moves past newer changes by position and is refused with
  `session.stale` where it overlaps them, because that editor has the text and sorts it out with the person.
- Only the conflicting properties of a change on disk become a proposal; the rest is committed. The other
  statements of a file someone just wrote must not vanish from it. Every other transaction is proposed as a whole.
- While a file does not parse, operations on the other files read what it last declared; an operation on it is
  `ops.frozen`.
- `extract_component`, the group "Project" and closing a todo are not operations of `zap_protocol::op` yet.
- People accept proposals; an agent can only take back its own. What an agent
  sends is a proposal whatever token it came with (@security). At most 200 proposals of one that is no person are
  open at a time (`ops.too_many_proposals`).

== Session

A session is an editor server on a working tree. Its state is the files on disk (written through, @nextfs),
the participants, the journal with their undo histories, and the open proposals; design, views and findings
are derived from the files. There are no unsaved changes. A Git commit is an act of a human or an agent; the
session suggests the message (from the transactions' intents) and the co-authors (from the journal). A
session always runs inside an editor server (next section).

== Editor server <editorserver>

The editor is not a window but a running process on a project: the *editor server* (`zap_session::editor`). The model is
Typst, where a compiler keeps the project open, recompiles incrementally on every change, and a preview follows
live. The editor server is the same for a board, except that it also accepts edits.

It holds the working tree, one build database per open context (@buildgraph), the running checks, the journal,
the proposals and the participants. Everything else is a *client* that attaches:

#table(
  columns: (auto, 1fr),
  [Client], [What it does],
  [UI (editor)], [Sends transactions; shows scene, findings and presence.],
  [Live view], [Read-only: shows schematic, layout (2D/3D), findings and BOM and follows every change. In the
    browser at an address of the server; also as a second window, on a second screen, or as a link for watching.],
  [Agent (API, MCP)], [Reads, queries, proposes transactions, receives findings and images (@agentsession).],
  [Text editor (language server)], [VS Code, Zed, Neovim: the language server attaches to the same server;
    typing in the text editor moves the live view. It builds the context the editor shows, unless its settings name
    one.],
  [Command line], [`zap check`, `zap export` etc. attach to a running server through the project's state (@security)
    instead of starting cold (@nextfs).],
  [File system], [The server watches the files. A change by any tool (`sed`, an editor, an agent without MCP) is a
    transaction of `disk`, one by Git of `git`, merged on the tree (@mergemodel).],
)

The server runs *with* or *without* a UI. Headless is not a separate mode but a server that currently has no
editor client attached: an agent can work alone, and a person later opens the live view or the editor and sees
the same state including its history and the agent's proposals.

#table(
  columns: (auto, 1fr),
  [Where], [How the editor server runs],
  [Desktop], [Inside the application's process; additionally opens a local endpoint for agents, live view and text
    editors.],
  [Terminal], [`zap edit` starts it headless in the project folder and prints the address of the live view.
    Corresponds to `typst watch` plus preview.],
  [Browser], [Never in the browser: the web client connects to `zap edit --web` on the user's machine or to a
    hosted server (@clientserver).],
  [Hosted (planned)], [`zap edit --web` in a Firecracker sandbox per session (e2b-minimal), managed by a Rust
    `zap-control` and reached through its gateway; a local child process where there is no KVM (@nexte2b).],
  [CI], [Short-lived: start, check, export, exit.],
)

One protocol for all clients (an in-process channel locally, WebSocket otherwise): transactions in; scene
changes, findings, presence, proposals and history out. Clients subscribe to what they need (a viewport, a
layer, a list of findings) and receive only changes. The subscriptions are the queries of the registry
(@queryregistry).

#decision[Thin clients, tools on the server][The server is authoritative for the session, and every client is
thin: it holds the scene and the view state and computes no design (@clientserver). Latency-critical tools
(drag, interactive routing) run on the server and are budgeted end to end (@perfbudgets); the client predicts
only rigid moves. Locally both halves run in one process, so nothing crosses a network. A copy of the core in
a browser worker is a later option, not planned.]

Consequences for the structure: the UI contains no design logic and no state of its own besides view and input;
every tool (including the router) lives in the core and is a command of the registry (@commandregistry), so it is
reachable for agents and tests as well. The server must survive a crash of the UI, and the UI a restart of the
server.

== Merging on the syntax tree <mergemodel>

#decision[Three-way merge on the syntax tree, written through][The editor server is the single writer of its
working tree; there is no CRDT. Every participant (UI, agent, CLI, disk) submits transactions against a base
revision, and the server rebases them on the current tree by statement key (@stmtkeys). Independent statements
and different properties of one statement merge. Where two transactions change the same property of the same
statement, *the transaction committed first wins* and the later one becomes a proposal of its author, whoever it
is: disk changes are stamped when the watcher settles, UI transactions when the server accepts them. Agents
always work as proposals (@agentsession), so they never win a conflict. The same tree three-way merge serves
the live rebase, the disk peer (@nextfs), `zap merge` as Git's merge driver (@gitmerge) and the semantic diff.
Rejected: a tree CRDT (Loro), because the server is authoritative anyway and a second identity system beside
paths would have to be reconciled with Git on every commit.]

What this buys over a text merge:

- Two participants changing different properties of the same object both win; changing the same property is a
  conflict on that property, shown as a proposal, instead of interleaved characters.
- A rename is one operation, not a deletion and an insertion, so concurrent edits to the renamed object
  follow it; it leaves a `moved` when the old path was saved or is in `zap.lock`.
- Structured operations are tree edits; they never produce invalid syntax. Only free typing can, and only in
  the file being typed (see "Unparseable files", @transactions).
- Once a design has settled, the session pins the placement in `zap.lock/place/`, as the participant `solver`: nobody's
  undo takes it back, and typing never waits for it. Routes are pinned by `zap solve`,
  or in the editor by `design.solve`, which `query.solve` shows before.
- With write-through, the only conflict window is the debounce of the writer (a pause in typing, a running
  drag) plus the watcher's quiet time of 50 ms; outside it disk and session agree. Conflicts are rare.
- Semantic conflicts (A deletes a part, B wires it) are ordinary compiler errors that name both transactions.

=== Statement keys <stmtkeys>

Rebase, merge, diff, write-back and provenance identify a statement by its *key*: a declaration by its path; a
fact by its identity (@facts): the `let` name, else its function and subject path (`ch[3]#place@r_fb`); two
unbound facts with the same key in one instance are the error `fact.duplicate`. The remaining statements
(`use`, `connect`, `moved`) are keyed by their content within their module. The key is the same inside a
session and across Git; there are no hidden ids in the files, and renames are followed through `moved`.

=== Undo <undo>

Undo is per participant over the journal: everyone undoes their own transactions.

- An undo is a new forward transaction, the inverse of the participant's last committed transaction, rebased
  like any other. If someone else's later transaction changed the same property, the undo becomes a proposal
  ("undo conflicts with `claude`'s change").
  - What an undo does when it meets a later change of the same statement is a rule of the language's
    specification (`spec/spec.md`, section 21.2): another property merges, the same one becomes a proposal, and nothing of
    anybody else is lost.
- Undoing an accepted proposal undoes it for the participant who accepted it.
- A change of `HEAD` (participant `git`: checkout, reset, pull) closes all undo histories; open proposals are
  kept only if they rebase.
- Histories live in memory; a restart of the server starts with empty histories (the disk is the state).
- Cursor, selection and viewport are ephemeral and are not stored.

*Built.* The one seat for a writing person is gone; every person with the right writes, each window with an undo
history of its own. A tree CRDT was not needed: the server orders the transactions, and keys identify the statements.
What was missing was the rename. A merge over many transactions compares only the first and the last text, where a statement
one person renamed and another gave a new value looks like another statement, so an undo from before the rename became a
proposal without need. Now each entry of the journal keeps what it renamed, also a name typed letter by letter, and a
rebase follows these through (`Rename::follow`). Tested with two people and an agent on one module, headless and over
WebSocket, and with random interleavings of two people: on properties of their own the result is always that of two separate
stacks, and on shared ones no undo changes a value somebody else set last. The session panel and the status bar say of everyone,
person or agent, which view or file is in front of them and what they selected; the canvases mark the selections.

*Built.* An operation on an object that somebody else renamed during its round trip lands on the object under its new
name: the paths and the component it names are followed through the renames since its base (`ops/renamed.rs`). Whether somebody
changed the same property is compared under the names of now too.

Not built: the place of others' cursors inside a text; the shown context (@contextsem) is one for the whole session, so
whoever switches it switches it for all. What an operation says as text of the language (the pins of a connection, a fact, a
layout statement) and the design paths of `SetArguments` are not followed: with an old name in it, it is refused as an unknown path.

Measured with two clients (`crates/session/zap-session/tests/journal.rs`):

- *Keys under free typing.* A statement taken apart and typed again keeps its key: a change of another
  participant, made against the statement as it was, lands on the retyped one. In between the file does not parse,
  so nothing is matched against half a statement.
- *Cost.* A three-way merge of a generated layout file with 10 000 tracks (909 kB) takes 5 ms, with
  1 000 tracks 1 ms (release build, one changed statement per side); the budget
  of a transaction is 50 ms (@perfbudgets). Runs of statements all versions share are left out before anything is
  parsed (`merge/cut.rs`); a property test holds the result equal to that of the whole files. What remains is linear in
  the statements that differ: a side that changed most of a large file, or a rename that reaches it, still costs a
  parse of the whole, which took 0.68 s for 10 000 tracks before.

== Git <gitmerge>

The editor is not a Git client; commits, branches and pushes stay with Git. It shows the state of the files and
settles a merge that Git left open, statement by statement ("Git-aware files" in chapter 19). What the tool adds:

- `zap diff` and `zap merge` are registered as Git's diff and merge drivers for `.zap` files, `zap.lock` and its files by
  `zap init`: `.gitattributes` in the project, which is committed, and the commands in the configuration of this
  repository, which is not, so every clone runs `zap init` once. The global configuration is never touched. The
  configuration names the program by its full path; after moving it, `zap init` again.
- `git diff` shows object-level changes ("`r_hi.value`: 24kΩ becomes 27kΩ", "`c3` moved by 1.2mm"); it is no patch, so
  `git diff --no-ext-diff` shows the lines. The pictures of a change are drawn by `zap diff --view` and in
  the editor (@nextdiff). `git difftool` opens neither: it hands over copies of single files and names no revision, while a
  comparison needs the whole project of each state. `zap diff --view OLD NEW` takes the same names of revisions.
- Merges, rebases and cherry-picks are resolved per statement key. Independent changes merge cleanly. A true conflict is
  listed by path and property and stands between Git's conflict markers, only around the statements concerned;
  everything else in the file is merged. A file with syntax errors merges by line.
- *Renames across files.* Git calls the driver per file. A rename in `main.zap` still reaches the layout file edited on
  the other branch: the driver reads the renames from the commits being merged, which Git names in the labels, and uses
  them only if their files are the versions it was given. Where Git names no commits (a stash, several bases, a Git
  that does not pass the labels), the file is merged by itself.
- *Several bases* (a criss-cross merge) are merged into one by a second driver that leaves the base's text where they
  conflict: a side's text there would make the other side's look like the only change.
- *The lock under merge.* `zap.lock` merges by section and entry. Both branches chose another part: the base's entry
  stands, marked as open; none stands where the base has none. This stops no merge: `zap check` reports `lock.stale`
  for the entry and `zap lock` solves it again with least change. Entries priced against a snapshot or board count
  that did not win are marked too. A designator given twice stays with the part that had it, else with ours; the other
  part is numbered again. A lock with entries this build does not know merges as text. Pin files (@pinlock)
  merge by the same rule per file (`supply::merge::entries`), context by context and item by item: what both sides solved
  differently goes back to the base, and the next solve starts there. A package both sides changed differently is `deps.unlocked` until `zap deps update`.
- A change of `HEAD` under a running session is a transaction of `git` (@undo).

== Agents in the session <agentsession>

An agent always connects to a session, never to "the project", and is a participant like a person:

- The person sees the agent's cursor, selection, what it is looking at, and every transaction in the history.
- *Agents always work in proposals.* Their transactions sit in a layer above the state, are shown highlighted,
  and are accepted or rejected by a human, individually or in bulk. Accepting commits them as transactions of
  the agent, accepted by the human; both are in the journal.
- The agent gets the same feedback as the UI: compiler errors, ERC, DRC, degrees of freedom, test results.
- Headless is the same editor server without an attached UI (CI, batch agent); the live view can be added at any
  time, and the proposals wait for a person.

Three ways in, one participant model:

#table(
  columns: (auto, 1fr),
  [Way], [How],
  [MCP or HTTP], [With a token minted for the agent (@security): rights `read` or `propose`, path scopes,
    operation groups, expiry.],
  [Own worktree], [For agents that edit files with a shell. `zap agent start --name claude` creates
    `.zap/agents/claude/` as a Git worktree at `HEAD` with the session's current files, registers the
    participant `claude` and returns its scoped token. The server watches that worktree as a second disk peer;
    its changes become proposals of `claude` in the main session, rebased like any transaction. `zap agent
    stop` removes it. The owner token never enters the worktree.],
  [Main working tree], [A process that writes the project folder directly acts as `disk`, with the owner's
    rights (@participants). This is documented as full trust, not as an agent mode.],
)

What `zap agent start` does in detail (`zap::server::trees`, `zap_session::editor`):

- It asks the running `zap edit` with the owner token of the project's state (@security) and prints the directory and the token.
  `--only PATH`, `--groups`, `--expires 8h` and `--read-only` narrow the rights. The worktree has a state
  of its own with the agent's token (mode 0600), outside of it, so `zap mcp` run there attaches as the agent.
- All changes in a worktree are *one* standing proposal that follows the files. What the session takes in meanwhile is
  written into the files of the worktree the agent has not changed; what is not proposed, and why, is in
  `.zap/status.json` there.
- The server opens the files of a worktree step by step without following links, reads no special files and never
  runs Git inside it: the agent can write all of it, its `.git` file included.
- `participants.json` in the project's state keeps the participants over a restart: names, rights, the hashes of the
  tokens, and the state each worktree started from.
- `zap agent stop` ends the token and its connections and removes the worktree; open proposals stay. It refuses while the
  worktree has files, commits or refused changes that nothing else has, unless `--force` is given.
- `zap edit` and `zap export` refuse to run in the worktree of an agent.

An agent without a worktree does not see its own open proposals in files, queries and findings. Changes that need each
other belong in one call; or it works in a worktree, where its files have them.

== Interfaces: API and MCP <apisurface>

HTTP API, MCP, CLI queries, protocol subscriptions and the language server's custom requests are generated
from two registries (@queryregistry): every build query and every command is declared once and appears in all
interfaces; mutations are the one `apply(Transaction)` (@transactions). No tool table is written by hand. The
editor server provides them locally (`zap edit`); hosted sessions provide the same behind the gateway
(@nexte2b).

#table(
  columns: (auto, 1fr),
  [Group], [Content],
  [Project], [Files, the context list, builds, artifacts],
  [Queries], [Every registered query: instances, nets, parameters, geometry, findings, BOM; search over paths and
    properties (MCP `run_tool` with `query.<name>`, HTTP `GET /q/<name>`, `zap q <name>`)],
  [Transactions], [Dry run with findings, apply, undo; accept and reject proposals],
  [Commands], [Every UI tool by id (`command.<id>`), so an agent can do what a person can],
  [Session], [Join (WebSocket), presence, `focus` (steer a person's viewport to a place)],
  [Rendering], [Image of a region (SVG/PNG) of schematic or layout, with highlighting, so the model sees what
    the person sees],
  [Library and docs], [Part search by constraints; language reference and library docs],
  [Tests], [`run_tests`, `read_waveform` (@testing)],
  [Conversion], [Import and export of all formats from @interop],
)

For agents the language itself is the best interface: it is text, type-checked, and the compiler answers with
precise errors. Operations and commands are for spatial work (placing, routing), where text is unwieldy.

*Built:* the HTTP routes, `zap q`, `zap command`, the language server's `zap/query/<name>` and what MCP offers come
from the registries, and a test calls every entry over the command line, MCP and the protocol. A model reads the list of its
tools with every step, so MCP has twelve and not one for each entry: `get_project`, `read_files`, `edit_text`,
`apply_operation`, `proposals`, `render`, the queries `findings`, `ready`, `parts` and `positions`, and `find_tool` and
`run_tool`, which find and run every query and command by its id. The answer to a change has the findings it would cause, a
change of text included (`dry_run` of `EditText`). A dry run of operations (`dry_run` of `Apply`) also has what the rules over the
board would find that they do not find now; the board is laid out for it off the editor's thread. There is no `save` (@nextfs).
*Not built:* subscriptions to single queries (a session sends scenes, findings and files as deltas), search over
properties, language docs and the test tools.

== Security <security>

- *Tokens are per participant:* `{participant, rights: read | propose | write, paths, operation groups,
  expiry}`, minted by the server (`zap agent start`, or the gateway for hosted users). Agents get at most
  `propose`. The owner token never enters the project, an agent worktree or a
  hosted sandbox's files. The server checks rights on every transaction; nothing relies on the client.
- *Nothing in the project is believed.* What gives rights or is taken for a result (where the server runs, tokens,
  logins, open proposals, the hold of `zap batch`, results of engines) is in the user's own state directory,
  `~/.local/state/zap/<hash of the project's path>` (`ZAP_STATE_DIR`; directories 0700, files 0600), and never in the
  repository, where its author could have put it (`zap::server::state`). `.zap/` has only the worktrees of agents and
  the status they are told. Links in the project are not followed, for reading and for writing.
- *Human-only acts:* trusting a WebAssembly module (@wasmtrust), waivers of class `safety` (@verification),
  accepting others' proposals, settling a merge Git left open, making a fab folder in spite of the findings against the board (`design.export`), approving a release (`zap release --approve`). A non-human transaction touching them is always a
  proposal.
- *Hosted:* the Git credential never enters the sandbox; `zap-control` pushes through a credential helper
  scoped to `zap/<session>`; outbound network of a sandbox only to the template's allowlist (Git, package
  hosts) (@nexte2b). Threat model: `docs/hosting-security.md`.
- *Prompt injection:* text from dependencies, datasheets and part data reaches agents marked as foreign data
  (`source: dependency`) in every query result.
- *Foreign code:* WebAssembly modules and package generators run without an environment, without network and
  under fuel (@wasmabi); Zap code mode is safe by construction (@codemode).

*Where this is checked.* Every way in (WebSocket, HTTP, MCP, a worktree) ends in a message to the session core with
the authority of its token. `zap_session::rights::admit` and `judge` decide there and nowhere else; the journal commits
only with the permit `judge` hands out. The adapter in front (`zap::api::access`) decides who is let in at all: the
host allowlist, the origin check and the token, else 401. Of tokens only SHA-256 hashes are kept, and hashes are
compared in constant time. Making and ending tokens (`/api/participants`, `/api/agents`) needs the owner token itself; the
cookie of a browser logged in with `zap edit --web` (`zap::api::login`) is not enough.

#table(
  columns: (auto, 1fr),
  [Attacker], [What stands against it],
  [An agent that sends what it likes], [Its name, kind and rights come from its token, not from what it says; its
    level is at most `propose`; paths and groups are checked on every request; nothing non-human accepts a proposal.],
  [An agent that writes what it likes into its worktree], [Its files only become proposals; links, special files and a
    forged `.git` lead the server nowhere else; the owner token is in no file there.],
  [Whoever finds an old token], [Tokens expire and can be ended, both of which close their connections at once. The
      kept file has hashes only.],
    [The author of a repository somebody opens], [State of a server in it is ignored; links in it lead nowhere; its
      WebAssembly runs only when a person trusts it (@wasmtrust).],
  [A web page in the owner's browser], [Host and origin checks; the login cookie does not make tokens.],
  [Another user of the machine], [Every server `zap` starts has a token; the files with tokens have mode 0600.],
  [A process of the same Unix user that leaves its worktree], [*Nothing here.* It can read the state of the
    project and write its files. An agent nobody trusts needs a Unix user or a sandbox of its own (@nexte2b).],
)

Rights limit changes, not reading: a token of level `read` sees the whole design. Rules carry no class `safety` yet, so
every new or changed waiver of a non-human counts as one, and trust in a WebAssembly module is guarded as the `[trust]`
section of the manifest. A `cli` participant commits what is no human-only act.

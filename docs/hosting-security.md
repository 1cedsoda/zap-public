# Hosted sessions: setup and threat model

Decision and architecture: `docs/19-next.typ`, "Hosted editing in sandboxes". Rights inside a session:
`docs/12-sessions.typ`, "Security". This file says how the parts in `deploy/` and `crates/app/zap-control` are run, what
each of them trusts, and what is not protected.

## Setup

```sh
deploy/build.sh                          # static zap and zap-control, image zap-control:local
cd deploy && mkdir -p secrets            # files that user 1000 can read
openssl rand -hex 32 > secrets/control-token
: > secrets/git-token                    # lines of https://user:token@github.com/owner/repository
: > secrets/users                        # lines of `zap-control user` (hosted only)
export ZAP_REPOS=https://github.com/ada/ ZAP_PERSON='Ada Lovelace <ada@example.com>' E2B_API_KEY=...
docker compose --profile kvm up -d       # or: --profile local
docker compose --profile kvm run --rm zap-control template build /usr/share/zap-editor
```

Hosted, additionally: `--profile hosted`, `ZAP_AUTH=token`, `ZAP_DOMAIN=zap.example`,
`ZAP_PUBLIC_URL=https://zap.example`, `ZAP_SESSION_DOMAIN=zap.example`, and a certificate for `zap.example` and
`*.zap.example` (`ZAP_CERTS`, `ZAP_TLS="/certs/fullchain.pem /certs/key.pem"`). `deploy/e2e.py` runs one session through a
gateway with `ZAP_AUTH=none`. `deploy/resume.py` measures how long a paused session takes to come back, against the
2 s of docs/11: `deploy/resume.py local` without sandboxes, `deploy/resume.py e2b` with them (the key in `E2B_API_KEY`).

## What is protected

1. The Git credential, and every branch but `zap/<session>`.
2. The host, and one session from the others.
3. A person's session from other people, from web pages and from agents with fewer rights.
4. The work in a session.

## Who trusts whom

```
browser, agent --> gateway --> zap-control api --> e2b-minimal --> sandbox: zap edit, shells, agents
  stranger         people       sessions, Git       root on host    stranger
```

| Part | Has | Believes |
| --- | --- | --- |
| gateway | hashes of people's tokens, logins in memory, `control-token` | nothing a client or a sandbox sends |
| `zap-control api` | Git credential, `E2B_API_KEY`, owner tokens of the editors, tokens of the people in them (SQLite, mode 0600) | the gateway on who the person is; nothing a sandbox says |
| e2b-minimal | root on the host | `zap-control` (API key) |
| sandbox | the project, the owner token of its own editor (memory of one process) | nobody has to believe it |

## Tokens

| Token | Made by | Lives | Opens |
| --- | --- | --- | --- |
| person's token | `zap-control user` | until its line is deleted | the gateway as that person |
| login cookie | gateway, for a token | 7 days, or a restart | the main host only |
| ticket | gateway, for a login | 60 s, once | one session's host, for its cookie, in the browser that asked |
| session cookie | gateway, for a ticket | 7 days, or a restart | one session's host only |
| person's participant token | the editor, asked by `zap-control` | with the session | the editor as that person; the gateway adds it, no client sees it |
| agent's token | the editor, asked for by the owner | `expires_in`, 30 days at most, or until taken back | one session, at most `propose` |
| owner token | `zap-control` | with the session | everything in one editor; no request from outside is ever sent with it |
| `control-token` | the operator | until changed | the API of `zap-control`, on loopback |

All are 256 random bits. The gateway keeps hashes only and compares them in constant time. `zap-control` keeps the owner
and participant tokens readable, because it has to send them.

**The way out** is one (`Control::revoke`), for `DELETE /sessions/{id}/agents/{name}`, `DELETE
/sessions/{id}/members/{name}` and a person whose line in the file of the people is gone. `zap-control` forgets the token
first, which works at once and needs nothing from the sandbox. Then the editor forgets it and closes the connections; if
the session sleeps, that happens before anybody gets in again. Besides, the gateway asks for every open connection every
15 s whether exactly the person or agent who opened it may still be there, and else closes it. A login belongs to the
token it was made with: a new token ends the logins of the old one.

## Attackers

**A web page in a person's browser.** The `Host` must be a name of the gateway (DNS rebinding). A request with an
`Origin` or `Sec-Fetch-Site` of another page is refused, except a followed link. This covers WebSockets. No CORS header
of an editor gets through.

**The page of a hostile session.** Everything under a session's address comes out of its sandbox, so its scripts are the
sandbox's. With `ZAP_SESSION_DOMAIN` each session is an origin of its own: it cannot read another session or the gateway.
It is the *same site*, so `SameSite` does not stop its requests; the origin check does. `__Host-` cookies keep it from
planting a login. `Set-Cookie`, `Clear-Site-Data` and service workers of a session do not get through. Logins need such a
domain (`--auth token` refuses to start without one).

**A client that lies.** It cannot name its sandbox, its token or its address: `E2b-*`, `X-Forwarded-*`, `Cookie`,
`Authorization` and `?token=` are taken off, and the gateway sets its own. A GET with a body is refused. A bearer token is
never treated as the person of the machine, whatever it is (`--auth none`).

**A link that logs in as somebody else.** A ticket works only in the browser that asked for it, which the session's host
recognizes by a cookie.

**The author of the repository.** Nothing in it is believed: the editor's state is outside of the working tree
(`docs/12-sessions.typ`, "Security"), and links in it are not followed.

**A person who is not a member.** Gets the same 404 as for a session that does not exist. Only the owner of a session
invites, makes agent tokens, takes people and agents out and removes it.

**A hostile sandbox** (an agent under prompt injection, a malicious repository):

- *The host and other sandboxes:* a Firecracker microVM. Its ports need the traffic token, which `zap-control` gives only
  to the gateway.
- *The network:* with an empty `ZAP_OUTBOUND` no data goes out or comes in. Otherwise the named hosts are reached (by the
  name in TLS or HTTP), and names are resolved.
- *Git:* no credential is in the sandbox. Commits leave as a bundle that `zap-control` fetches with
  `transfer.fsckObjects` into a bare repository; nothing is checked out, no hook or configuration from it runs. The push is
  one fixed refspec, `zap/<session>`, never forced. The credential helper answers for the one repository only.
- *A few objects that stand for billions of files:* no command walks through all files of a commit; every Git process has a
  limit of time (120 s, 300 s with the host), output (1 MiB), memory (3 GiB) and file size (1 GiB), a pause of 200 000
  new objects, a session's repository of 3 GiB.
- *CI of the Git host:* a session starts from a branch or tag of the host, or from a commit on one of its branches, never
  from a pull request. A branch with a commit that is on no branch of the host and touches `.github/`, `.gitlab-ci.yml` or the like (`git.rs`) is not pushed, because the host
  would run it with the repository's secrets. The session shows it as its trouble and keeps the work.
- *What it answers, or does not:* every call has 120 s, a pause as a whole 8 minutes; a command may say 4 MiB, other
  answers have limits of their own. What takes longer is noted as the session's trouble. Sessions do not wait for each
  other, and removing with `force` does not wait at all. What it says is parsed as data. Names, intents and errors are cut to one line and escaped.
- *The commit message:* intents are list items, so none passes for a trailer; people come from the member list.

**Another container or user on the host.** `zap-control api`, e2b-minimal and the gateway listen on loopback only. The
first two ask for a token; without `E2B_API_KEY` neither the `e2b` service nor `zap-control` starts. The directories of
`zap-control` are for its user only.

**Loss.** A session whose commits did not get to the Git host is neither removed after the retention nor by its owner
without `force`.

## Not protected

- **`ZAP_BACKEND=local` separates nothing.** An editor, and whatever runs in it, is a process of the same user as
  `zap-control` and can read the Git credential and the database. For one person's own repositories.
- **`ZAP_AUTH=none` has no login.** Every program and every Unix user that reaches the loopback port is the person. On a
  shared machine use `--auth token`.
- **Path addresses (`/s/<session>/`) share one origin.** The page of one session can use the others and the gateway's
  forms. `ZAP_SESSION_DOMAIN=localhost:8080` gives each a host on one machine too (Chrome and Firefox lead
  `*.localhost` to loopback).
- **e2b-minimal is root on the host.** A hole in it or in Firecracker is a hole in the host: give it a machine of its own.
- **Authorship inside a sandbox is a claim.** Whoever has a shell there can commit under any name to `zap/<session>`.
  Review the branch like any other; do not let CI treat it as trusted.
- **Inside a sandbox there is one user, with `sudo`.** Whoever has a shell there can read the owner token from the
  editor's memory and then accept proposals or make tokens *in that session*. The rights of an agent hold for one that
  comes through the gateway, or that stays with its tools; the boundary for the others is the sandbox and the review of
  the branch.
- **An allowed host is a way out.** Whatever can be written to a host in `ZAP_OUTBOUND` can carry the project away, and
  the allowlist goes by name. With any host allowed DNS works too, and a question for a name can carry data.
- **CI that names no file listed in `git.rs`** (an external service that builds every branch with its own configuration)
  still runs for `zap/*`. Exclude those branches there.
- **People see the whole project.** Rights limit changes, not reading. Every member may write.
- **An agent that works in the sandbox does not keep it awake.** Only requests through the gateway count; after `ZAP_IDLE`
  the session is committed and paused, and its processes go on when it is resumed.
- **No limit per person.** `ZAP_MAX_SESSIONS` holds for all together, and a member can keep a session awake. The services
  have a limit of memory in `compose.yaml` and none of disk: at worst it is `ZAP_MAX_SESSIONS` times the 3 GiB above.

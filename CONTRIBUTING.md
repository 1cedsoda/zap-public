# Contributing

Bugs and questions are welcome as issues: the smallest `.zap` source that shows it, what you expected, and the version
(`zap --version`).

Before a larger change, open an issue. `docs/17-roadmap.typ` says what comes next and what was decided; `AGENTS.md` says how the code
is laid out, which crate may use which, and how it is tested. It holds for people as well.

A change is ready when `tools/gates.sh` passes. Stages by name run alone: `tools/gates.sh test clippy`.

*No collected data.* Answers of distributors, datasheets and pictures of websites stay out of the repository, also as test fixtures.
`tools/check_no_data.py` looks for them.

## Licence of what you contribute

A contribution is under the licence of the path it changes (`LICENSE.md`): Apache-2.0 for the language, its standard library, the
examples and the documentation, FSL-1.1-ALv2 for the program. Send only what you wrote or may pass on under it, and name the source of
what is not yours.

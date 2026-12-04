# Evidence studies

What happened after kinds of filings, measured the same way every time (roadmap Phase 4). History, never predictions or advice.

* `method.v1.md`: the common method (entry, measures, yardsticks, ranges, survivorship counts).
* `specs/<name>.v<N>.md`: one study each (question, population, groups, contrasts, what was expected before running). Versioned like event rules: a changed spec is a new version.
* Specs are committed before their study is first run; results stay local (`data/studies/`, the database), because they are computed from the user's own price file (ADR 0003).

Run one with `oe study <name>`; `oe study --list` lists them.

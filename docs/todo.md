# TODO

Project work queue.

- `/todo <text>` captures a new item with a generated slug.
- `/todo` (no arguments) lists pending slugs.
- `/implement <slug>` plans and implements a pending item.
- `/implement` (no arguments) lists pending items and asks
  which to act on.

While an item is being implemented it gets a working planning
doc at `docs/issues/<slug>.md` (problem, plan, decisions). It is
removed when the item lands, with any durable decision promoted
into the reference docs first -- see the `/implement` skill.

Each item is a headed entry: an `### <slug>` heading, a
`**Summary:**` line, then any prose body. Add and complete items
through `cargo xtask todo`; completing one removes it, and git
history records what shipped. The file is this introduction, then
items only, and `list`, `add` and `done` refuse it otherwise. Below
the first item, every heading must be an item (an `## Notes` section
is refused). Anywhere in the file, an `###` heading must be an item:
a kebab-case slug (`### Foo Bar` is refused) with a `**Summary:**`
line under it. A heading in the introduction uses `##`. Do not
hand-edit the file: `todo add` refuses
a body line that would read as a heading, and a hand edit can slip
one in.

# Skills interface contract

The public interface of `SPEC-skills.md`.

## Commands and flags

| Command                      | Flag or argument   | Value                   | Default    | Rule                              |
| ---------------------------- | ------------------ | ----------------------- | ---------- | --------------------------------- |
| `agents-bunker skill list`   | none               | none                    | none       | `skills:two-skills-are-shipped`   |
| `agents-bunker skill show`   | `<name>`           | a skill                 | required   | `skills:two-skills-are-shipped`   |
| `agents-bunker skill show`   | `--file`           | a path inside the skill | `SKILL.md` | `skills:two-skills-are-shipped`   |
| `agents-bunker setup skills` | `--yes`, `--print` | none                    | off        | `skills:skills-land-for-the-user` |

## File formats

### `<skill folder of an agent>/<name>/SKILL.md`

- Encoding and syntax: UTF-8 Markdown with YAML front matter, by the Agent Skills format
- Rule: `skills:skills-land-for-the-user`. The version stands in [the list of the setup](../SPEC-setup/interface-contract.md#file-formats), and in no file of a skill

| Field         | Type   | Required | Meaning                                        |
| ------------- | ------ | -------- | ---------------------------------------------- |
| `name`        | string | yes      | `agents-bunker-setup` or `agents-bunker-use`   |
| `description` | string | yes      | What the skill does, and when an agent uses it |

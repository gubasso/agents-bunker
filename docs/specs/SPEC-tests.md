# Tests Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`tests:test-has-one-place` — A test has one place](#teststest-has-one-place--a-test-has-one-place)
  - [`tests:snapshot-is-for-large-output` — A snapshot is for a large output](#testssnapshot-is-for-large-output--a-snapshot-is-for-a-large-output)
  - [`tests:real-time-proves-a-limit` — Only a time limit needs real time](#testsreal-time-proves-a-limit--only-a-time-limit-needs-real-time)
  - [`tests:jail-is-never-replaced` — Nothing takes the place of the jail](#testsjail-is-never-replaced--nothing-takes-the-place-of-the-jail)
  - [`tests:test-touches-nothing-real` — A test touches nothing real](#teststest-touches-nothing-real--a-test-touches-nothing-real)
  - [`tests:person-runs-the-release-checks` — A person does the checks that need something real](#testsperson-runs-the-release-checks--a-person-does-the-checks-that-need-something-real)
- [Unenforced](#unenforced)

<!--TOC-->

## Purpose

What is special about the tests of `agents-bunker`: where a test stands, which programs it starts for real, and what a person does before a release. How an acceptance test comes from a rule and cites it with `VERIFIES`, and how a test of unbuilt work carries its mark, is in `sdd method acceptance-tests`. The rules for both are `spec-to-code:an-acceptance-test-proves-a-rule` and `spec-to-code:a-test-of-unbuilt-work-carries-a-mark` in [Spec to Code](./SPEC-spec-to-code.md).

## Requirements

### `tests:test-has-one-place` — A test has one place

Each acceptance test MUST stand in `tests/acceptance/`, in the file of the spec whose rule or contract it proves.

A test that proves rules of two specs stands in the file of one of them. A test of a command that proves no rule stands in `tests/cmd_<name>.rs`. Every command has a test in one of the two places, and no test stands in both. Where a `Verify:` line names several tests, all of them exist before one of them passes, because the runner passes over a name that it does not find.

#### Scenario: A test that proves something of two specs

- GIVEN a new test proves a rule of `SPEC-jail.md` and a line of the contract of the doctor
- WHEN the author writes it into `tests/acceptance/doctor.rs`
- THEN no other file holds it, and the `Verify:` line of the rule names it with `doctor::`

Verify: reviewer confirms that each acceptance test stands only in the file of a spec that it proves, and each command has a test

### `tests:snapshot-is-for-large-output` — A snapshot is for a large output

The author MUST use a snapshot test only where a large output must stay the same and an acceptance test cannot check it well.

A snapshot test compares a whole output with a stored copy.

#### Scenario: A short output

- GIVEN a rule says which three values a command prints
- WHEN the author writes its test
- THEN the test compares the three values, and no stored copy of the output exists

Verify: reviewer confirms that each snapshot test has a large output that an acceptance test cannot check well

### `tests:real-time-proves-a-limit` — Only a time limit needs real time

Where a test waits for real time, the test MUST prove a time limit that a spec promises, its exceptions included, and run only at the push stage or as a check by a person.

To wait for an event, such as an open port, is no wait for real time, because the test goes on as soon as the event comes. The test of `tokens:short-lived-token-is-renewed` uses a service file with a short interval. The test of `shipped-files:github-app-tokens-are-renewed` reads the interval in the shipped file, and a person runs the session of three hours, by `tests:person-runs-the-release-checks`.

#### Scenario: A limit and its exception

- GIVEN a command of a token source ends after 30 seconds, except where it can ask on a terminal, by `tokens:agent-login-has-a-source`
- WHEN a test types the answer after 35 seconds
- THEN the test waits these 35 seconds, and it runs at the push stage and not at a commit

#### Scenario: A port that opens

- GIVEN a test starts the gateway and needs an open port
- WHEN the port opens
- THEN the test goes on at once, with no fixed pause

Verify: reviewer confirms that each test that waits for real time proves a time limit of a spec or its exception, and runs only at the push stage or as a check by a person

### `tests:jail-is-never-replaced` — Nothing takes the place of the jail

Each test of the jail MUST start the real `bwrap` on the real kernel.

Where the jail cannot start, the test fails, and nothing skips it. A missing tool fails each test that needs it. A test that proves less on some kernels, or on a host that lacks a folder which the test looks at, passes there, and says in its output what it did not prove. Only one part of a test of the jail can put another program in the place of `bwrap`, to show a refused or a failed start or to hold a start back, and the same test also starts the real one.

#### Scenario: A host with no `bwrap`

- GIVEN a host has no `bwrap`
- WHEN the acceptance tests run
- THEN each test that starts the jail fails, and none counts as passed or skipped

#### Scenario: A kernel that proves less

- GIVEN a test proves that the jail closes the abstract sockets of the host, and the kernel cannot close them
- WHEN the test runs
- THEN it passes, and its output says that it did not prove this part

Verify: reviewer confirms that each test of the jail starts the real `bwrap`, no test skips itself, and each test that can prove less says so in its output

### `tests:test-touches-nothing-real` — A test touches nothing real

Each test MUST touch nothing of the user and no real service.

It has its own home folder, its own runtime folder, a cleared environment, and made-up secrets. `git`, `rclone`, `git-annex`, `ssh`, `gh`, and `glab` are the real programs, and the servers behind them are fake. A fake server listens only on the loopback network or on a Unix socket. For `systemctl`, `cargo`, `nix`, and each agent, a small program of the test takes the place of the real one. Only a check of `tests:person-runs-the-release-checks` uses a real login, a real service, or a real systemd. In a throwaway virtual machine, a test uses the home folder, the runtime folder, and the systemd of that machine.

#### Scenario: A host in use

- GIVEN the user has a login of `gh` in the home folder, and a gateway of the user runs
- WHEN all acceptance tests run
- THEN the login and the gateway are as before, and no request reached a server outside the host

Verify: reviewer confirms that outside the checks by a person, no test reads or changes a file, a login, or a service of the user, and none sends a request outside the host

### `tests:person-runs-the-release-checks` — A person does the checks that need something real

When a release is due, a person MUST first do each check of this table that the release needs.

| Check                                                                                                                                                                                                                                                                                     | When                                                                                | It serves                                                                                                         |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| One login of Claude Code for three sessions over a night, by [its steps](./SPEC-shipped-files/interface-contract.md#the-check-of-the-shared-login)                                                                                                                                        | Before the first release                                                            | `shipped-files:four-agents-are-shipped`                                                                           |
| Whether Claude Code ends a renewal of its login after the stop signal                                                                                                                                                                                                                     | Before the first release                                                            | `shipped-files:four-agents-are-shipped`                                                                           |
| The variable of the login folder of Claude Code works in the jail                                                                                                                                                                                                                         | For each new version of Claude Code that the project adopts                         | `shipped-files:four-agents-are-shipped`                                                                           |
| The commands of Codex cannot read its login, with the real Codex and a real login                                                                                                                                                                                                         | Before the release that brings the part, and again before a release that changes it | `shipped-files:codex-commands-cannot-read-the-login`                                                              |
| The shipped file `opencode` works in the jail, with the real OpenCode                                                                                                                                                                                                                     | Before the release that brings the part, and again before a release that changes it | `shipped-files:four-agents-are-shipped`                                                                           |
| Each shipped large file tool with a real storage service                                                                                                                                                                                                                                  | Before the release that brings the part, and again before a release that changes it | `shipped-files:shipped-tool-file-is-proven`                                                                       |
| A session of three hours with a GitHub App                                                                                                                                                                                                                                                | Before the release that brings the part, and again before a release that changes it | `shipped-files:github-app-tokens-are-renewed`                                                                     |
| The tests `setup::setup_makes_a_host_ready`, `setup::gateway_starts_with_the_session`, and `setup::gateway_refuses_a_broken_start` with a real systemd in a throwaway virtual machine. They fail elsewhere, so no hook runs them                                                          | Before the release that brings the part, and again before a release that changes it | `setup:setup-makes-a-host-ready`, `setup:gateway-starts-with-the-session`, `setup:gateway-refuses-a-broken-start` |
| A new start after an update, with a real systemd in a throwaway virtual machine. One more step is a start after several failures, by the command and by an update. In two more steps, an update starts nothing: after the user stopped the service, and after setup removed the path unit | Before the release that brings the part, and again before a release that changes it | `setup:update-restarts-the-gateway`, `setup:gateway-starts-with-the-session`                                      |
| A start of the gateway when a missing program file comes back, in the same way                                                                                                                                                                                                            | Before the release that brings the part, and again before a release that changes it | `setup:update-restarts-the-gateway`                                                                               |
| `agents-bunker uninstall`, and the script of the uninstall with and without the program, in the same way. One unit file is a link                                                                                                                                                         | Before the release that brings the part, and again before a release that changes it | `setup:uninstall-leaves-the-files-of-the-user`, `setup:uninstall-works-without-the-program`                       |
| The test `jail::command_gains_no_new_privileges` in a normal terminal. It fails inside a session, so no hook runs it                                                                                                                                                                      | Each release                                                                        | `jail:layout-has-safe-defaults`                                                                                   |
| Each run of an agent with one of the two skills                                                                                                                                                                                                                                           | Before the release that brings the part, and again before a release that changes it | The rules of [the skills](./SPEC-skills.md#unenforced) that ask for a run or a session                            |

Where the second column names a release that changes the part, a new version of the outside program in the check that the project adopts counts too, for example of Codex, and so does a change of a service, such as the GitHub API. A finished test that a hook does not run carries no mark, by `spec-to-code:a-test-of-unbuilt-work-carries-a-mark`. The filter in the command of the hook leaves it out, and never the default filter of the runner, because that one also acts on a `Verify:` command.

#### Scenario: A release with an open check

- GIVEN a release changes how the program renews the token of a GitHub App, all hooks passed, and nobody ran the session of three hours after this change
- WHEN the maintainer wants to publish the release
- THEN the release waits for this check

Verify: reviewer confirms that a person did each check of the table that the release needs

## Unenforced

| Rule                                   | Reviewer confirms                                                                                                                             |
| -------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| `tests:test-has-one-place`             | Each acceptance test stands only in the file of a spec that it proves, and each command has a test                                            |
| `tests:snapshot-is-for-large-output`   | Each snapshot test has a large output that an acceptance test cannot check well                                                               |
| `tests:real-time-proves-a-limit`       | Each test that waits for real time proves a time limit of a spec or its exception, and runs only at the push stage or as a check by a person  |
| `tests:jail-is-never-replaced`         | Each test of the jail starts the real `bwrap`, no test skips itself, and each test that can prove less says so in its output                  |
| `tests:test-touches-nothing-real`      | Outside the checks by a person, no test reads or changes a file, a login, or a service of the user, and none sends a request outside the host |
| `tests:person-runs-the-release-checks` | A person did each check of the table that the release needs                                                                                   |

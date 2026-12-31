# Write Set Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`write-set:projects-are-read-only` — The projects folder is read-only](#write-setprojects-are-read-only--the-projects-folder-is-read-only)
  - [`write-set:session-writes-its-repository` — A session writes its own repository](#write-setsession-writes-its-repository--a-session-writes-its-own-repository)
  - [`write-set:session-writes-its-folder` — A session outside a repository writes its folder](#write-setsession-writes-its-folder--a-session-outside-a-repository-writes-its-folder)
  - [`write-set:sibling-worktree-can-be-created` — A session can create a sibling worktree](#write-setsibling-worktree-can-be-created--a-session-can-create-a-sibling-worktree)
  - [`write-set:patterns-open-more-folders` — Patterns open more folders](#write-setpatterns-open-more-folders--patterns-open-more-folders)
  - [`write-set:bad-pattern-stops-the-start` — A bad line stops the start](#write-setbad-pattern-stops-the-start--a-bad-line-stops-the-start)
  - [`write-set:git-hooks-stay-protected` — The git hooks and configuration stay protected](#write-setgit-hooks-stay-protected--the-git-hooks-and-configuration-stay-protected)
  - [`write-set:protected-files-join-the-guard` — More project files can be protected](#write-setprotected-files-join-the-guard--more-project-files-can-be-protected)
  - [`write-set:envrc-is-writable-by-default` — An environment file is writable by default](#write-setenvrc-is-writable-by-default--an-environment-file-is-writable-by-default)
  - [`write-set:start-folder-is-inside-the-projects` — The start folder is inside the projects](#write-setstart-folder-is-inside-the-projects--the-start-folder-is-inside-the-projects)
  - [`write-set:git-folders-stay-inside-the-projects` — A git folder outside the projects opens nothing](#write-setgit-folders-stay-inside-the-projects--a-git-folder-outside-the-projects-opens-nothing)

<!--TOC-->

## Purpose

Which folders of the projects an agent can write, and which files stay protected inside them. The rest of the view belongs to `SPEC-jail.md`. The configuration keys are in [the interface contract](./SPEC-write-set/interface-contract.md), and the grammar of a line is in [that of the jail](./SPEC-jail/interface-contract.md#a-line-of-show-or-write).

## Requirements

### `write-set:projects-are-read-only` — The projects folder is read-only

The jail MUST show the folders of `jail.projects` read-only, except for the write set of the session.

#### Scenario: A neighbor project

- GIVEN `~/Projects` is the projects folder, and a session starts in `~/Projects/foo`
- WHEN a command writes to `~/Projects/bar/README.md`
- THEN the write fails, and the file is readable

#### Scenario: A projects folder behind a link that a session can change

- GIVEN the agent file in use opens `~/x` for writing, `~/x/ext` is a link to `~/private`, which holds `a.key`, and `jail.projects` is `["~/Projects", "~/x/ext"]`
- WHEN the user starts that agent in `~/Projects/foo`, and it wants to read `~/private/a.key`. Then the user runs `true` there with no agent, where `~/Projects/bar/ext` is the same link and stands in the list in place of `~/x/ext`
- THEN each exit code is 78, stderr names the link, `~/private`, and the line of `jail.projects`, and no command reads the file

#### Scenario: A link that no list names

- GIVEN `~/Projects/ext` is a link to `/data/ext`, `jail.projects` is `["~/Projects", "/data/ext"]`, and `~/Projects/foo` is a repository
- WHEN the user runs `agents-bunker run -- true` in `~/Projects/foo`
- THEN the exit code is 0

#### Scenario: A linked projects folder that no list names

- GIVEN `~/Projects` is a link to `/data/projects`, the configuration has no `jail.projects`, `jail.write` is `["~/"]`, and `~/.gitconfig` and `~/.config/git` exist
- WHEN the user runs `agents-bunker run -- true` in `/data/projects/foo`
- THEN the exit code is 78, and stderr names `~/Projects` and shows `jail.projects = ["/data/projects"]`

#### Scenario: A renamed folder above a projects folder

- GIVEN the agent file in use opens `~/x` for writing, `jail.projects` is `["~/Projects", "~/x/a/ext"]`, and no link is on the way
- WHEN a command in a session renames `~/x/a`, and the next session starts with another agent file
- THEN the rename fails, and the next session sees the files of `~/x/a/ext` as before

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=write_set::projects_are_read_only) | test(=write_set::folder_above_a_projects_folder_stays_in_place) | test(=write_set::link_that_no_list_names_stops_nothing) | test(=write_set::linked_projects_folder_that_no_list_names_shows_its_line) | test(=write_set::projects_folder_behind_a_link_below_another_one_stops_the_start)'`

### `write-set:session-writes-its-repository` — A session writes its own repository

When a session starts strictly inside a projects folder and in a git repository, the write set MUST hold the start folder, the git folder, the main checkout, and each linked worktree.

An agent can change the files that lead from one of these to another. A git folder, a main checkout, or a worktree that is not in the checkout of the start folder counts only when both sides name each other. The `.git` file of a worktree names its entry in the git folder, and that entry names the `.git` file. For a submodule, `core.worktree` names its folder. The program follows no other name. It resolves the links of a projects folder and of the folders above it. A name with another symbolic link in its path does not count.

A folder of `jail.projects` itself never counts, and neither does a worktree that holds the main checkout. A path inside one of these places that a `!` line of `jail.write` closes, or that a line of `show` keeps read-only, stays read-only, by `jail:user-extends-the-layout`. So does the git folder of the user behind a link, also where it is one of these places itself or holds the start folder. The session then starts, and it can only read there.

Where the `.git` of the start folder leads to a place outside its checkout that does not name it back, that place is not in the write set, unless a line of `jail.write` opens it. The session starts, and stderr names the file and the place. The user documentation says that `git worktree repair` corrects a worktree that the user moved, and that the user first makes sure that the place is the right repository.

The user documentation lists three limits. An agent can make a folder above the project a repository, or a worktree of a repository that has no main checkout in it. An agent can also replace the project with a link to a neighbor. The next session there can then write in that folder. Where the user deleted the folder of a linked worktree by hand, the git folder of its repository still names it. A session of a neighbor can create that folder again with a `.git` file that names this entry, so both sides name each other. A session that the user starts there then counts as one of that repository, gets its variables, and can write in it. The way out is `git worktree remove`, or `git worktree prune` after a removal by hand.

#### Scenario: A start in a linked worktree

- GIVEN `foo` has a linked worktree `foo@fix`
- WHEN a session starts in `foo@fix` and commits
- THEN the commit is in the git folder of `foo`, and the session can also write in `foo`

#### Scenario: A read-only file in the repository

- GIVEN `jail.show` holds `~/Projects/foo/deploy.sh`, and a session starts in `foo`
- WHEN a command writes to `deploy.sh`, renames it, and creates another file beside it
- THEN stderr of the start does not name `deploy.sh`, the write and the rename fail, and the new file is on the host

#### Scenario: A bare repository in a hidden folder

- GIVEN `~/Projects/h/.git` is a file that names `~/Projects/h/.bare`, a bare repository with the worktree `~/Projects/h/main`
- WHEN one session starts in `h` and another in `h/main`, and each one makes a commit in `h/main`
- THEN both commits pass

#### Scenario: A changed git file that names a neighbor

- GIVEN an agent changed the `.git` file of `foo@fix` so that it names the git folder of `~/Projects/bar`, or a worktree entry in it
- WHEN the next session starts in `foo@fix`, and a command writes to `bar` and to its git folder
- THEN both writes fail, and stderr names the `.git` file

#### Scenario: A changed worktree entry that names a neighbor

- GIVEN an agent added a worktree entry to the git folder of `foo`, and its `gitdir` names `~/Projects/bar/.git`
- WHEN the next session starts in `foo`, and a command writes to `bar`
- THEN the write fails

#### Scenario: Other ways to a neighbor

- GIVEN the `.git` of `foo` is a link to the git folder of `~/Projects/bar`, or a `commondir` in its worktree entry names that folder, or its `core.worktree` names `bar`
- WHEN the next session starts in `foo`, and a command writes to `bar` and to its git folder
- THEN both writes fail

#### Scenario: A folder above as a worktree

- GIVEN `~/Projects/g` holds `foo` and `bar`, and an agent made `~/Projects/g` a linked worktree of `foo`, with a name on both sides
- WHEN the next session starts in `foo`, and a command writes to `bar`
- THEN the write fails

#### Scenario: A stale worktree entry and a link

- GIVEN `bar` has a worktree entry for the deleted `~/Projects/bar@old`, the `.git` file of `foo` names that entry, and `~/Projects/bar@old` is a link to `foo`
- WHEN the next session starts in `foo`, and a command writes to `bar`
- THEN the write fails

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=write_set::session_writes_its_repository) | test(=write_set::file_that_a_line_shows_stays_read_only_in_the_repository)'`

### `write-set:session-writes-its-folder` — A session outside a repository writes its folder

When a session starts strictly inside a projects folder and in no git repository, the write set MUST hold the start folder and the matches of `jail.write` only.

#### Scenario: Notes with no repository, and protected folders

- GIVEN `~/Projects/notes` is not in a repository, `~/Projects/foo` is one, and `jail.protected` holds `~/Projects/notes/old/` and `~/Projects/foo/hooks/`. `jail.write` holds `~/Projects/foo/hooks/sub/`, `jail.show` holds `!*.key`, and `sub` holds `a.key`
- WHEN one session starts in `~/Projects/notes`, one in `~/Projects/notes/old`, and one in `~/Projects/foo/hooks/sub`
- THEN the first one writes there, and it cannot write in `~/Projects`. The other two start and cannot write in their start folder, and the last one can write `~/Projects/foo/a` and cannot read the content of `a.key`

Verify: `cargo nextest run --test acceptance -E 'test(=write_set::session_writes_its_folder)'`

### `write-set:sibling-worktree-can-be-created` — A session can create a sibling worktree

When a session starts in a git repository whose main checkout is strictly inside a projects folder, the write set MUST let it create an entry beside the main checkout, and keep each entry that is already there read-only, except the worktrees of that repository, each entry that a line of `jail.write` opens, and each symbolic link. A session can replace a link there, and the user documentation states this risk. Where a path of `jail.projects`, a line of `show`, or a `!` line of `write`, as the list writes it and with no wildcard, goes through such a link, the start stops, by `jail:read-only-inside-writable`.

The user documentation states one more risk. A tool that looks for its files in the folders above a project can take a new entry that a session created beside its own project. Such files are the settings or plugins of an agent such as OpenCode, `.cargo/config.toml`, and the instruction files of Claude Code, pi, and OpenCode. The first two can start a command on the host in each neighbor project. The instructions weigh more where an agent runs with bypassed permissions, because no question stands between the text and a command. A repository in a folder of its own, such as `~/Projects/foo.ws/foo`, keeps the new entries in that folder. A session can also create so many entries there that no session starts in a repository of that folder, until the user deletes or moves them on the host. The start names the folder, by `jail:user-extends-the-layout`.

#### Scenario: A new worktree

- GIVEN `~/Projects` holds `foo` and `bar`, and a session starts in `foo`
- WHEN it runs `git worktree add ../foo@new`, and then removes it with `git worktree remove`
- THEN both commands pass, and a write to `bar` fails

#### Scenario: A neighbor that a line opens

- GIVEN `~/Projects` holds `foo`, `bar`, and `baz.ws`, `jail.write` holds `~/Projects/*.ws/`, and a session starts in `foo`
- WHEN a command writes to `baz.ws`, and then to `bar`
- THEN the first write passes, and the second one fails

#### Scenario: A line that goes through a link beside the project

- GIVEN `~/Projects/ext` is a link to `/data/ext`, which holds `a`, and `~/Projects/foo` is a repository
- WHEN the user runs `agents-bunker run -- true` in `foo` with `~/Projects/ext/a/` in `jail.show`, then with `!~/Projects/ext/a/` there, then with that `!` line in `jail.write`, and then with `~/Projects/ext/a/` in `jail.write`
- THEN the first three exit codes are 78, and stderr names `~/Projects/ext`, `/data/ext`, and the line. The last one is 0

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=write_set::sibling_worktree_can_be_created) | test(=write_set::line_through_a_link_beside_the_project_stops_the_start)'`

### `write-set:patterns-open-more-folders` — Patterns open more folders

Where a line of `jail.write` opens a projects folder itself or paths inside it, the write set MUST hold each path that it matches when the session starts.

A line that names the projects folder itself, such as `~/Projects/`, opens the whole folder, also another projects folder inside it, wherever in the projects the session starts. The rules on the git hooks, the protected folders, the `!` lines, and the hidden places hold in it as for each other opened path. A line that matches at each depth, such as `*.ws/`, acts in the projects by the [contract of the jail](./SPEC-jail/interface-contract.md#a-line-of-show-or-write). Each other line opens something there only where its part before the first segment with a wildcard names a projects folder or a place inside one. So `~/`, `~/*/`, and `~/**/*.ws/` open nothing in `~/Projects`, by `write-set:projects-are-read-only`. The user documentation says so, and names the line for the projects folder as the way to open it. In each rule of this spec, `jail.write`, where it opens a path, also means the `write` of a catalog file in use, with the same limits. A missing path that this `write` names is still created, by `jail:missing-path-is-handled-by-its-kind`. The rules on the lines and their order are those of `jail:user-extends-the-layout`. The program looks for the matches only once, at the start.

A path with a symbolic link below a projects folder matches no line that opens it, by `jail:links-stay-links`. For a `!` line with no wildcard, `jail:read-only-inside-writable` holds. A line that matches nothing adds nothing. A folder that the program cannot read is skipped with no message. Neither one stops the start.

#### Scenario: Every workspace except one group, and a part of that group

- GIVEN `jail.write` is `["~/Projects/**/*.ws/", "!~/Projects/work/"]`, and later it also holds `~/Projects/work/a*.ws/` as its last line
- WHEN a session starts in `~/Projects/a.ws/a` with each of the two lists
- THEN each session writes in `~/Projects/b.ws` and cannot write in `~/Projects/work/b.ws`, and only the second one writes in `~/Projects/work/a1.ws`

#### Scenario: The projects folder itself, and a folder above it

- GIVEN `~/Projects` and its folders `foo` and `bar` are repositories, `~/.gitconfig` and `~/.config/git` exist, and `jail.write` is `["~/", "~/*/", "~/**/bar/"]` and later `["~/Projects/"]`
- WHEN with each of the two lists, and then with the second one as the `write` of a tool file in use and no `jail.write`, one session starts in `foo` and one in `~/Projects` itself, and a command in each writes `bar/a`, `bar/.git/hooks/pre-commit`, and `~/Projects/.git/hooks/pre-commit`
- THEN with the first list, each write fails. In the two other cases, both sessions write `bar/a`, and each write of a hook fails

#### Scenario: A workspace of a later hour

- GIVEN a session runs with the line `~/Projects/*.ws/`
- WHEN the user creates `~/Projects/new.ws` on the host
- THEN the running session cannot write there, and the next session can

#### Scenario: A link with a matching name

- GIVEN `jail.write` is `["~/Projects/**/*.ws/"]`, and `~/Projects/evil.ws` is a link to `~/Projects/bar`
- WHEN a session starts in `~/Projects/a.ws/a`, and a command writes to `~/Projects/bar`
- THEN the session starts, and the write fails

#### Scenario: A line with no match and a closed folder

- GIVEN `jail.write` is `["~/Projects/old.ws/", "~/Projects/**/*.ws/"]`, no `old.ws` exists, and `~/Projects/closed` has the mode 0000
- WHEN the user runs `agents-bunker run -- true`
- THEN the exit code is 0, and stderr names neither of them

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=write_set::patterns_open_more_folders) | test(=write_set::lines_match_once_at_the_start)'`

### `write-set:bad-pattern-stops-the-start` — A bad line stops the start

If a line of `show` or `write` is outside the grammar, then `agents-bunker run` on the host MUST exit with 78, name the line and its reason, and start no command. For a line with an inner slash and no start, the message shows both correct forms.

#### Scenario: A path with no start

- GIVEN `jail.show` holds `!docs/a.key`
- WHEN the user starts a session
- THEN the exit code is 78, stderr names the line, `!~/docs/a.key`, and `!**/docs/a.key`, and no command ran

Verify: `cargo nextest run --test acceptance -E 'test(=write_set::bad_pattern_stops_the_start)'`

### `write-set:git-hooks-stay-protected` — The git hooks and configuration stay protected

The jail MUST bind the `.git` folder of each main checkout in the write set onto itself, so that no command can rename it, and show `hooks`, `config`, `commondir`, and `config.worktree` in it read-only. The same holds for each bare repository in the write set with a linked worktree. Before the start, the program creates a missing `hooks` folder and a missing, empty `config.worktree`. A `commondir` directly in such a folder is allowed only where `config` is a file that the program can read, no link, and each of its lines shows at once that nothing speaks against it. Not allowed are a line that is no header, no key, no comment, and not empty, a line that ends with `\`, an include, a `]` in a name in a header, such as that of a branch, more text behind a header, and in each section a key `worktree` and a key `bare` with anything but `false`, such as `no` or a comment behind `false`. A comment on a line of its own or behind another value changes nothing. Capitals in the name of a section or a key, or in the value `false`, do not count, and neither a byte order mark nor white space of any kind at the start of a line hides anything. There, the program creates a missing one with `./` and a line feed, and only a regular file with this content passes. Elsewhere, it creates none, and none passes. If one does not pass, the start stops with exit code 78, also where the session starts in another project. The program looks for each reason to stop that it can find before it creates the first file, so a start that stops for one changes nothing in any repository. The message names the path, says to delete what is there, and whether the next start creates the right file or none. Where `config` is the reason, it also names that file, the number of the line where there is one, the possible reasons in one sentence and never the content of the line, and what the user can change. Where there is no number, because `config` is a link, missing, or not readable, the message says in place of the reasons that the program cannot read that file. A `config` or a `commondir` that is longer than 1 MiB, or that is a special file such as a pipe, counts as one that the program cannot read. This also holds for the `config` of the repository of the start folder, and such a start keeps each protection except that for a new `commondir`. Where the `config` of such a folder allows no `commondir` and none is there, the start goes on, and one line on stderr says so and names the repository and its `config`. It gives that number and those reasons, or says that the program cannot read that file. For several repositories, it names the one of the start folder, or any other one where that one is not concerned, and the number of the rest. No line comes where a plain `bare = true` is the only cause, and a `bare` with no value, with another spelling such as `yes`, or with a comment behind it is not plain. With another cause, the number is that of its line. The program creates a file only where none exists, follows no link, and removes nothing, so a failed write can leave a part of it, which the next start names. Where it cannot create or write one, or where a wrong `commondir` came after the look, `jail:failed-start-runs-nothing` holds, and stderr names the path. The mode is that of a normal file, for the other users of a shared repository. Two first starts at once never call a right file wrong. Where a line of `jail.write` opens a projects folder that is a repository, the `.git` in it, or the `.git` folder of another main checkout, such as `~/Projects/bar/.git/`, that folder or that checkout is such a main checkout too, and nothing else in it opens for that reason. The user documentation says that a line for only a part of a `.git`, such as `~/Projects/bar/.git/hooks/`, can open it with no such protection, so that a session can change what git on the host starts, and to name the whole `.git`. It also says that a line with a wildcard, such as `~/Projects/**/hooks/`, can match the `hooks` or `config` of a bare repository with another name than `.git`, and then opens them where that repository is not in the write set.

Outside the jail, the program starts no git command that can run a command, a filter, or a helper that the settings or the attributes of a repository name, where a session can write them. It reads these files itself, or runs that git inside the jail. This covers the project of a context. Where neither way is possible, the program does not do the action and says so. A setting of the user in a place that no session can write stays as it is. The reviewer confirms this by reading the code.

Where a part of such a path is a symbolic link, except `commondir` itself, the jail does not protect it. The session starts, and stderr names the path. The jail follows no link there, creates nothing, and shows no new file for the path.

This protection stops only a direct change of what this rule names. A session has other ways to make git on the host start a command, in a project that it can write. The user documentation says so, and that git and git-annex on the host are not safe there. A plain `git status` can start a command of the session, or bring in a private file. So it advises to run git inside the jail there, and gives these examples. A command can replace a symbolic link in the path. Where a line of `jail.write` opens a folder above a project, a command can rename its folder and create a new one, except where `jail:read-only-inside-writable` keeps it in its place. A linked worktree has no protection, because git could then not remove it. When a program of the host replaces a protected file or folder, the new one is writable until the session ends, so the advice is to restart the session. The git folder of a submodule has no protection, also for a start in the submodule. A repository nested in a checkout, which can also be a linked worktree, has it, also for the files of `write-set:protected-files-join-the-guard`, only where the session starts in it or in one of its linked worktrees, or where a line of `jail.write` that opens a path, wherever it stands in the list, gives the full path, with no wildcard, of the repository, of its `.git` folder, or of a folder between the repository and the nearest checkout around it. The same limit holds for a bare one with a linked worktree. Only a checkout strictly inside the nearest projects folder around the repository is such a checkout. The user documentation says to protect a nested repository with such a line. Without the protection, an agent that the user starts there outside the jail can run a hook from a settings file that a session changed. A repository that comes into an opened folder during a session has none until the next session. The user documentation says plainly: A repository that a session created is content of the session. The user looks at its `config`, its `config.worktree`, its `commondir`, and its `hooks` folder before using git there on the host. A later protected start keeps what is there already and cleans nothing. The search for main checkouts below a line of `jail.write` enters no `node_modules`, `target`, or `.direnv` folder, so a repository there has none, except the main checkout of the start folder. A session can write `hooks` and `config` of a bare repository in its write set with no linked worktree, and git on the host uses them. A repository whose `config` allows no `commondir` by the condition above has no protection for a new one. Until the next start stops, git on the host can use the hooks and the configuration of another folder, or work in the wrong folder, where `git clean` deletes files of the user. The user documentation names the forms, first a `]` in the name of a branch, because git writes it by itself, and then a comment behind `bare = false` and a value that ends in a backslash. The way out is to rename the branch and to change the name in its section of `config` by hand, because git leaves the old one there, to move a comment to a line of its own, or to put the value in double quotes. A bare repository with linked worktrees and with `bare = true` in its `config` never has this protection, and no message says so where that is the only cause, also for a plain `bare = true` in another section than `core`. A normal clone with linked worktrees gets it. The user documentation also names the price. `commondir`, which names the same folder, and the empty `config.worktree` stay after the session. A user whose later change of `.git/config` allows no `commondir` deletes `commondir`, because git ignores `core.bare` and `core.worktree` beside it, and the next start stops. `git count-objects -v` reports shared folders as garbage. Each repository needs about five protected paths, so about 550 fit below one opened folder in a session with 162 variables, and more stop the start, by `jail:user-extends-the-layout`. `git sparse-checkout`, `git submodule absorbgitdirs`, and a plain rename or a hard link between the project and `.git` fail in a session, so git-annex can copy a large file in place of a move. They work on the host, but git is not safe there in a repository that a session can write, as this rule says. The user documentation also says that a session reads a token in the address of a remote, a password in `http.proxy`, and a header in `http.extraHeader` of `.git/config`, and the login of a direct address in `pyproject.toml` or `uv.lock`. It names two ways out for git: a credential helper and a service of agents-bunker.

#### Scenario: A planted hook

- GIVEN a session starts in the repository `~/Projects/a.ws/a`, and `jail.write` holds `~/Projects/bar/.git/` of another repository
- WHEN a command writes `.git/hooks/pre-commit` in `a` and in `bar`, and then `bar/b`
- THEN all three writes fail, and a commit in `a` still passes

#### Scenario: A repository with missing files

- GIVEN a repository and a bare repository with the linked worktree `w` have no `hooks`, `commondir`, or `config.worktree`, the `config` of the bare one sets `core.bare` to true, the `commondir` of a third one names the git folder of the first, that of a fourth one is a link to a right file, and two more have a right file, one with a `core.worktree` and one with `core.bare` = `no` after a byte order mark. The `config` of the first one has a comment on a line of its own, that of a seventh one has a section for the branch `a]b`, and that of an eighth one an `include`, and neither has a `commondir`
- WHEN one session starts in each repository, two at once in the first, for the bare one in `w`, and in one session after the other a command writes `hooks/pre-commit` and `config.worktree`, in the first one also `commondir`, renames the git folder, and makes a commit
- THEN in the first two repositories, only the commits pass, and later `config.worktree` is empty in both, `commondir` holds `./` in the first one, and the bare one has none, with no line on stderr about it. The seventh and the eighth start go on, create no `commondir`, and name on stderr the repository, its `config`, and the number of the line, but not `a]b`. The other four starts exit with 78, stderr names the path, for the last two also the number of the line of `config`, and nothing there changed

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=write_set::git_hooks_stay_protected) | test(=write_set::git_hooks_stay_protected_in_each_main_checkout) | test(=write_set::form_of_the_configuration_decides_on_a_commondir) | test(=write_set::missing_files_of_a_repository_come_and_stay_closed) | test(=write_set::two_first_starts_at_once_accept_each_other) | test(=write_set::wrong_commondir_stops_each_start)'`

### `write-set:protected-files-join-the-guard` — More project files can be protected

The jail MUST show read-only, in each main checkout of the write set, each existing file and folder that the configuration or an agent file of the catalog lists under `protected_project_files`. This holds in each session, whichever agent runs, and also for a plain command. The agent files of the user count too. The limit of `write-set:git-hooks-stay-protected` for a repository nested in a checkout holds here too.

A symbolic link in such a path has the same result as in `write-set:git-hooks-stay-protected`.

A listed file that is missing when the session starts is not protected, and the program does not create it, so the project gets no new file. A command can also rename the folder of the file and create a new one, except where `jail:read-only-inside-writable` keeps it in its place. The user documentation lists both limits.

#### Scenario: The project files of another agent

- GIVEN the catalog holds the made-up agents `foo` and `bar`, the file of `bar` lists `.bar/settings.json` and `.bar/hooks`, and the project holds both
- WHEN a session of `foo` writes to `.bar/settings.json` and into `.bar/hooks`, and `agents-bunker run -- sh` does the same
- THEN each write fails

#### Scenario: Protect the environment file

- GIVEN the user adds `.envrc` to the list
- WHEN a command in the session changes `.envrc` of the project
- THEN the write fails

#### Scenario: A listed file that is missing

- GIVEN the list holds `.tool/settings.json`, and the project has no `.tool`
- WHEN a session starts
- THEN the project on the host still has no `.tool`

#### Scenario: A listed file that is a link

- GIVEN the list holds `.tool/settings.json`, and an agent replaced that file with a link to `~/private/key`, which no list opens
- WHEN the next session starts, and a command reads `.tool/settings.json`
- THEN the session starts, stderr names the file, and the read fails

Verify: `cargo nextest run --test acceptance -E 'test(=write_set::protected_files_join_the_guard)'`

### `write-set:envrc-is-writable-by-default` — An environment file is writable by default

Where no list names `.envrc`, the write set MUST leave it writable.

#### Scenario: An agent adds a tool to a project

- GIVEN the default configuration
- WHEN an agent changes `.envrc` in its own repository
- THEN the write passes, and the shell of the user decides whether to load the file

Verify: `cargo nextest run --test acceptance -E 'test(=write_set::envrc_is_writable_by_default)'`

### `write-set:start-folder-is-inside-the-projects` — The start folder is inside the projects

If a session on the host starts in a folder that is outside `jail.projects` and that no list of the configuration or of a catalog file in use shows, then `agents-bunker run` MUST exit with 70 and name `jail.projects`. The same holds for a start folder that a `!` line hides. One message serves each such case. It names the start folder, and says to start in a folder of the projects or to open this folder in the configuration.

A folder of the default layout, such as `/tmp`, does not count as shown. In a path of a list, the start folder keeps the access of that list. In a folder of `jail.projects` itself, only what `jail.write` opens by `write-set:patterns-open-more-folders` is writable. The user documentation warns never to add the home folder, `/tmp`, or a folder above the projects to `jail.projects`, because this opens everything in it, and because a session that uses OpenCode does not start with the home folder in the list, by `jail:links-stay-links`. It also says why the start stops there: the home folder and `/tmp` are private and empty in a session, and their files are gone at the end.

#### Scenario: A start in the home folder

- GIVEN `jail.projects` is `["~/Projects"]`
- WHEN the user runs `agents-bunker run -- true` in the home folder, and then in `~/Projects` itself
- THEN the first exits with 70, and stderr names the home folder and both next steps. The second runs with no writable folder in `~/Projects` except those that `jail.write` opens there

Verify: `cargo nextest run --test acceptance -E 'test(=write_set::start_folder_is_inside_the_projects)'`

### `write-set:git-folders-stay-inside-the-projects` — A git folder outside the projects opens nothing

The write set MUST leave out each git folder, main checkout, and worktree that is outside the folders of `jail.projects`, except a path that a line of `jail.write` names.

The resolved path decides, so a `..` or a link in a name opens nothing outside. A `..` alone is no reason to refuse a name, because git writes relative paths too. The user documentation says that git does not work in a session in a worktree of a repository whose main checkout is outside, because the data of the repository is absent there.

#### Scenario: A changed git file

- GIVEN an agent changed the `.git` file of a worktree so that it names a folder in `/srv`
- WHEN the next session starts in that worktree
- THEN the folder in `/srv` is not in the write set

#### Scenario: A name with two dots

- GIVEN an agent added a worktree entry to the git folder of `~/Projects/foo`, and its `gitdir` holds the full path of `~/Projects/../private/.git`
- WHEN the next session starts in `foo`, and a command reads a file in `~/private`
- THEN the read fails

Verify: `cargo nextest run --test acceptance -E 'test(=write_set::git_folders_stay_inside_the_projects)'`

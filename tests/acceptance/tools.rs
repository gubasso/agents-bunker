//! The tests of `SPEC-tools.md`.

use toml::Table;

use crate::support::Fixture;
use crate::support::forge::shipped_file;
use crate::support::storage::{Storage, annex_remote};

/// The names of the variables that a shipped tool file sets.
fn variables(fx: &Fixture, tool: &str) -> Vec<String> {
    let file = shipped_file(fx, &format!("tools/{tool}"));
    let table = file.get("env").and_then(toml::Value::as_table);
    table.into_iter().flat_map(Table::keys).cloned().collect()
}

/// The names of the variables of a session.
fn session_variables(fx: &Fixture, folder: &std::path::Path) -> Vec<String> {
    let text = fx.jail(folder, "env").go().exits(0).stdout;
    text.lines()
        .filter_map(|line| Some(line.split_once('=')?.0.to_owned()))
        .collect()
}

/// VERIFIES tools:listed-tool-opens-in-each-session
#[test]
fn listed_tool_opens_in_each_session() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.catalog(
        "tools/hammer",
        "description = \"A tool\"\nkind = \"tool\"\nshow = [\"~/.hammer.conf\"]\n\
         write = [\"~/.hammer/\", \"~/.hammer.log\"]\n\
         env = { HAMMER = \"steel\", HAMMER_HOME = \"~/.hammer\", HAMMER_CACHE = \"$XDG_CACHE_HOME/hammer\" }\ngit_config = { \"hammer.weight\" = \"2\" }\n\
         session_files = [{ path = \"~/.hammer.client\", content = \"of the tool\\n\" }, { path = \"~/.hammer.new\", content = \"of the tool\\n\" }]\n",
    );
    fx.write("~/.hammer.client", "of the user\n");
    fx.write("~/.hammer.conf", "heavy\n");
    let checks = [
        "test \"$HAMMER $HAMMER_HOME $HAMMER_CACHE\" = \"steel $HOME/.hammer $HOME/.cache/hammer\"",
        "test \"$(git config hammer.weight)\" = 2",
        "grep -q heavy ~/.hammer.conf",
        "test \"$(cat ~/.hammer.client ~/.hammer.new)\" = \"$(printf 'of the tool\\nof the tool')\"",
        "echo >> ~/.hammer.conf",
        "echo one > ~/.hammer/head",
        "echo one >> ~/.hammer.log",
    ];
    fx.mkdir("~/.hammer");
    fx.write("~/.hammer.log", "");

    let sealed = fx.can(&project, &checks);
    // The home folder of the jail is writable, but nothing there stays.
    assert_eq!(sealed[..4], [false; 4]);
    assert!(!fx.exists("~/.hammer/head"));

    fx.config("tools = [\"hammer\"]\n");
    fx.setup();
    assert_eq!(
        fx.can(&project, &checks),
        [true, true, true, true, false, true, true]
    );
    assert_eq!(fx.read("~/.hammer/head"), "one\n");
    // The client files are apart from the files of the user.
    fx.jail(&project, "echo more >> ~/.hammer.client; true")
        .go()
        .exits(0);
    assert_eq!(fx.read("~/.hammer.client"), "of the user\n");
    assert!(!fx.exists("~/.hammer.new"));
    let next = ["grep -q one ~/.hammer/head", "grep -q one ~/.hammer.log"];
    assert_eq!(fx.can(&project, &next), [true; 2]);

    // A value of the user stays as written.
    fx.config("tools = [\"hammer\"]\n[jail.env]\nHAMMER_HOME = \"~/mine\"\n");
    let session = fx.jail(&project, "echo \"$HAMMER_HOME\"").go().exits(0);
    assert_eq!(session.stdout, "~/mine\n");
}

/// VERIFIES tools:listed-tool-opens-in-each-session
#[test]
fn package_cache_of_uv_belongs_to_the_sessions() {
    // A package with one module. uv takes it from the file, with no network.
    const WHEEL: &str = "import zipfile
with zipfile.ZipFile('nail-1-py3-none-any.whl', 'w') as wheel:
    wheel.writestr('nail.py', 'SIZE = \"made-up-size\"\\n')
    about = 'nail-1.dist-info/'
    wheel.writestr(about + 'METADATA', 'Metadata-Version: 2.1\\nName: nail\\nVersion: 1\\n')
    wheel.writestr(about + 'WHEEL', 'Wheel-Version: 1.0\\nGenerator: test\\nRoot-Is-Purelib: true\\nTag: py3-none-any\\n')
    wheel.writestr(about + 'RECORD', '')
";
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.start(&["python3", "-I", "-c", WHEEL])
        .dir(&project)
        .go()
        .exits(0);
    fx.write(
        project.join("pyproject.toml"),
        "[project]\nname = \"foo\"\nversion = \"1\"\ndependencies = [\"nail\"]\n\
         [tool.uv.sources]\nnail = { path = \"nail-1-py3-none-any.whl\" }\n",
    );
    fx.write("~/.cache/uv/of-the-host", "content\n");
    let host = || {
        let mut state = fx.home_state();
        state.retain(|path, _| path.starts_with(fx.path("~/.cache/uv")));
        state
    };
    let before = host();
    fx.config("tools = [\"uv\"]\n");
    fx.setup();

    let sync = "uv sync --offline && .venv/bin/python -c 'import nail; print(nail.SIZE)'";
    let first = fx.jail(&project, sync).go().exits(0);
    assert_eq!(first.stdout, "made-up-size\n");

    let find = "grep -rq made-up-size \"$(uv cache dir)\"";
    assert_eq!(fx.can(&project, &[find]), [true]);
    assert_eq!(host(), before);
}

/// VERIFIES tools:tool-file-activates-nothing
#[test]
fn tool_file_activates_nothing() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/foo");
    fx.write(
        project.join(".envrc"),
        "export FROM_ENVRC=loaded\ntouch ran\n",
    );
    // The user allows each file of the projects folder.
    fx.write(
        "~/.config/direnv/direnv.toml",
        &format!("[whitelist]\nprefix = [\"{}\"]\n", project.display()),
    );
    let host = ["direnv", "exec", ".", "env"];
    let host = fx.start(&host).dir(&project).go().exits(0);
    assert!(host.stdout.contains("FROM_ENVRC=loaded"), "{host:#?}");
    std::fs::remove_file(project.join("ran")).expect("direnv loaded the file");
    fx.config("tools = [\"direnv\"]\n");
    fx.setup();

    let outcome = fx.ab(&["run", "--", "env"]).dir(&project).go();

    let outcome = outcome.exits(0).says(&["AGENTS_BUNKER_JAIL=1"]);
    for name in ["FROM_ENVRC", "DIRENV_DIR"] {
        assert!(!outcome.stdout.contains(name), "{outcome:#?}");
    }
    assert!(!fx.exists(project.join("ran")));
}

/// The files of a project that can hold a remote, each with its text.
fn remotes(fx: &Fixture, project: &std::path::Path) -> Vec<(&'static str, Option<String>)> {
    [".git/config", ".dvc/config", ".dvc/config.local"]
        .into_iter()
        .map(|file| {
            let path = project.join(file);
            (file, fx.exists(&path).then(|| fx.read(&path)))
        })
        .collect()
}

/// Runs a session with no command of the user about a remote, which changes none.
#[track_caller]
fn session_keeps_remotes(fx: &Fixture, project: &std::path::Path) {
    let before = remotes(fx, project);
    fx.jail(project, "echo ran").go().exits(0).says(&["ran\n"]);
    assert_eq!(remotes(fx, project), before, "{}", project.display());
}

/// VERIFIES tools:large-files-tool-is-per-project
#[test]
fn large_files_tool_is_per_project() {
    let fx = Fixture::new();
    let (photos, model) = (
        fx.repository("~/Projects/photos"),
        fx.repository("~/Projects/model"),
    );
    let storage = Storage::new(&fx, "nextcloud");
    let configure = |more: &str| {
        fx.config(&format!(
        "[projects.\"~/Projects/photos\"]\nlarge_files = {{ tool = \"git-annex\", storage = \"nextcloud\" }}\n\
         [projects.\"~/Projects/model\"]\nlarge_files = {{ tool = \"dvc\", storage = \"nextcloud\" }}\n{}{more}",
        storage.table
    ))
    };
    // git-annex deletes a test file while the user makes the remote.
    configure("allow.delete = true\n");
    fx.setup();
    {
        let _gateway = fx.gateway(&[storage.port]);
        // The user has no remote yet, and the program adds none.
        session_keeps_remotes(&fx, &photos);
        session_keeps_remotes(&fx, &model);
        annex_remote(&fx, &photos, storage.port);
    }
    configure("");
    let _gateway = fx.gateway(&[storage.port]);
    let url = format!("127.0.0.1:{}", storage.port);

    session_keeps_remotes(&fx, &photos);
    let remote_names = || fx.git(&photos, &["remote", "-v"]);
    let before = remote_names();
    fx.jail(
        &photos,
        "set -e; head -c 50000 /dev/urandom > big; git annex add --quiet big; git commit --quiet -m big
         git annex copy --quiet big --to st; git annex drop --quiet big; git annex get --quiet big; test -s big",
    )
    .go()
    .exits(0);
    let of_photos = storage.files();
    assert!(of_photos > 0, "git-annex stored nothing");
    assert_eq!(remote_names(), before);
    session_keeps_remotes(&fx, &photos);

    fx.jail(&model, "dvc init --quiet").go().exits(0);
    assert!(fx.exists(model.join(".dvc/config")));
    session_keeps_remotes(&fx, &model);
    let remotes_before = fx.git(&model, &["remote", "-v"]);
    fx.jail(
        &model,
        &format!(
            "set -e; head -c 50000 /dev/urandom > big; dvc add --quiet big
             dvc remote add --quiet --default st webdav://{url}/
             dvc remote modify --quiet st user agents-bunker
             dvc remote modify --quiet st password agents-bunker
             dvc push --quiet; rm -rf big .dvc/cache; dvc pull --quiet; test -s big"
        ),
    )
    .go()
    .exits(0);
    assert!(storage.files() > of_photos, "DVC stored nothing");
    // The remote is the one of the user, with nothing of the program.
    let config = fx.read(model.join(".dvc/config"));
    let added: Vec<&str> = config.lines().map(str::trim).collect();
    let url_line = format!("url = webdav://{url}/");
    assert_eq!(
        added,
        [
            "[core]",
            "remote = st",
            "['remote \"st\"']",
            &url_line,
            "user = agents-bunker",
            "password = agents-bunker",
        ]
    );
    assert_eq!(fx.git(&model, &["remote", "-v"]), remotes_before);
    session_keeps_remotes(&fx, &model);

    let (annex, dvc) = (variables(&fx, "git-annex"), variables(&fx, "dvc"));
    let own = |own: &[String], other: &[String], folder: &std::path::Path| {
        let session = session_variables(&fx, folder);
        assert!(own.iter().all(|name| session.contains(name)), "{session:?}");
        let mut other = other.iter().filter(|name| !own.contains(name));
        assert!(other.all(|name| !session.contains(name)), "{session:?}");
    };
    own(&annex, &dvc, &photos);
    own(&dvc, &annex, &model);
    let none = fx.repository("~/Projects/none");
    own(&[], &[annex, dvc].concat(), &none);

    // The address and the login also stand in a client file, and only in the
    // project of the tool.
    let own = fx.repository("~/Projects/own");
    fx.catalog(
        "tools/crate",
        "description = \"A tool\"\nkind = \"large-files\"\n\
         env = { CRATE = \"{storage_url} {storage_user} {storage_password}\" }\n\
         session_files = [{ path = \"~/.crate\", content = \"{storage_url} {storage_user} {storage_password}\\n\" }]\n",
    );
    configure(
        "[projects.\"~/Projects/own\"]\nlarge_files = { tool = \"crate\", storage = \"nextcloud\" }\n",
    );
    let show = "echo \"$CRATE\"; cat ~/.crate 2>/dev/null || echo none";
    let session = fx.jail(&own, show).go().exits(0).stdout;
    let lines: Vec<&str> = session.lines().collect();
    assert_eq!(lines.len(), 2, "{session}");
    assert_eq!(lines[0], lines[1]);
    let login = " agents-bunker agents-bunker";
    let address = lines[1].strip_suffix(login).expect("the fixed login");
    assert_eq!(address.trim_end_matches('/'), format!("http://{url}"));
    assert_eq!(fx.jail(&none, show).go().exits(0).stdout, "\nnone\n");
}

/// VERIFIES tools:no-large-files-tool-by-default
#[test]
fn no_large_files_tool_by_default() {
    let fx = Fixture::new();
    let project = fx.repository("~/Projects/photos");
    fx.git(&project, &["branch", "git-annex"]);
    let storage = Storage::new(&fx, "nextcloud");
    fx.config(&storage.table);
    fx.setup();

    let session = session_variables(&fx, &project);

    assert!(
        session.contains(&"AGENTS_BUNKER_JAIL".to_owned()),
        "{session:?}"
    );
    for tool in ["git-annex", "dvc", "rclone"] {
        for name in variables(&fx, tool) {
            assert!(!session.contains(&name), "{tool} set {name}");
        }
    }
}

//! The gateway, which serves the network services on the host.

mod forward;
mod service;
mod tls;

use std::convert::Infallible;
use std::io;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use rustix::fs::{CWD, FlockOperation, Mode, OFlags, ResolveFlags, fcntl_lock, openat2};
use rustix::io::Errno;
use rustix::process::{Flock, FlockType, fcntl_getlk};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;

use self::forward::answer;
use self::service::Served;
use self::tls::Tls;
use crate::adapters::bubblewrap::{Failure, create};
use crate::context::Context;
use crate::domain::key::printable;
use crate::domain::layout::{Node, broken_link};
use crate::error::AppError;
use crate::output;
use crate::services::lists::place;
use crate::services::load::Loaded;
use crate::services::session::{STATE, end_of, shown};

/// The file of the lock, in the state folder.
const LOCK: &str = "gateway.lock";

/// Takes the lock of the state folder. The gateway holds it until its end, and the
/// kernel frees it after each kind of end. The file stays.
///
/// The gateway must open this file only once. The kernel frees a lock of this kind
/// when the process closes any descriptor of the file.
/// SATISFIES gateway:one-local-port-per-service
pub fn lock(context: &Context<'_>) -> Result<OwnedFd, AppError> {
    let path = state_folder(context)?.join(LOCK);
    let not_created = |why: Errno| AppError::NotCreated(path.clone(), why.into());
    let flags = OFlags::CREATE | OFlags::RDWR | OFlags::CLOEXEC;
    let mode = Mode::RUSR | Mode::WUSR;
    let file = openat2(CWD, &path, flags, mode, ResolveFlags::NO_SYMLINKS).map_err(not_created)?;
    match fcntl_lock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(file),
        Err(Errno::AGAIN | Errno::ACCESS) => Err(AppError::Gateway {
            message: "another gateway is running for the same state folder".to_owned(),
            next: "use the running gateway, or end it first".to_owned(),
        }),
        Err(why) => Err(not_created(why)),
    }
}

/// Tells whether a gateway holds the lock of the state folder. It takes no lock and
/// creates nothing, so it never stops a gateway that starts. The gateway itself must
/// not call it.
pub fn is_running(context: &Context<'_>) -> bool {
    let Ok(Some(path)) = place(context, STATE) else {
        return false;
    };
    let path = end_of(context, &path).join(LOCK);
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let file = openat2(CWD, path, flags, Mode::empty(), ResolveFlags::NO_SYMLINKS);
    let holder = file.and_then(|file| fcntl_getlk(file, &Flock::from(FlockType::ReadLock)));
    matches!(holder, Ok(Some(_)))
}

/// Creates the state folder where it is missing, and returns its real place.
/// SATISFIES program:state-folder-is-closed
fn state_folder(context: &Context<'_>) -> Result<PathBuf, AppError> {
    let wrong = || AppError::WrongVariable(STATE.to_owned());
    let path = place(context, STATE)?.ok_or_else(wrong)?;
    if let Some((link, end)) = broken_link(&path, &|it| context.files.node(it)) {
        return Err(AppError::Gateway {
            message: format!(
                "the link {} leads to {}, which does not exist",
                shown(&link),
                shown(&end)
            ),
            next: "create that folder, or correct the link".to_owned(),
        });
    }
    let folder = end_of(context, &path);
    create(&folder, &Node::Folder).map_err(|why| match why {
        Failure::Link(link) => {
            AppError::NotCreated(link, io::Error::other("a new link took its place"))
        }
        Failure::Path(_, why) | Failure::System(why) => AppError::NotCreated(folder.clone(), why),
    })?;
    Ok(folder)
}

/// Opens the port of each enabled service. What does not open stops no other service.
pub fn open(runtime: &Runtime, context: &Context<'_>, loaded: &Loaded) {
    let tls = Tls::new(rustls_native_certs::load_native_certs().certs);
    for (name, service) in &loaded.config.services {
        let file = loaded.used.services.get(service.template(name));
        let served = file.and_then(|file| Served::new(context, name, service, file, tls.as_ref()));
        let why = match served {
            None => "this version of the gateway does not serve its kind".to_owned(),
            Some(served) => match runtime.block_on(TcpListener::bind(served.local)) {
                Ok(listener) => {
                    runtime.spawn(serve(listener, served, HEAD));
                    continue;
                }
                Err(why) => format!("{} does not open: {why}", served.local),
            },
        };
        output::note(&format!(
            "the service {} has no port: {why}",
            printable(name)
        ));
    }
}

/// The longest wait for the whole head of a request.
const HEAD: Duration = Duration::from_secs(30);

/// Answers each request to a service. A connection ends where the head of its next
/// request is not whole after the limit.
async fn serve(listener: TcpListener, service: Served, head: Duration) {
    let service = Arc::new(service);
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            // Too many files are open. The next look comes a little later.
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let service = Arc::clone(&service);
        let each = service_fn(move |request| {
            let service = Arc::clone(&service);
            async move { Ok::<_, Infallible>(answer(&service, request).await) }
        });
        let mut server = http1::Builder::new();
        server.timer(TokioTimer::new()).header_read_timeout(head);
        tokio::spawn(server.serve_connection(TokioIo::new(stream), each));
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Read as _, Write as _};
    use std::net::{Ipv4Addr, SocketAddr, TcpStream};
    use std::os::unix::fs::{MetadataExt as _, symlink};
    use std::os::unix::process::ExitStatusExt as _;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::{env, thread};

    use rustix::process::{Signal, getpid, kill_process};
    use tokio::runtime::Builder;

    use super::*;
    use crate::adapters::files::HostFiles;
    use crate::adapters::files::fake::FakeFiles;
    use crate::adapters::git::fake::FakeGit;
    use crate::services::load::load;

    fn with<T>(home: &Path, act: impl Fn(&Context<'_>) -> T) -> T {
        let git = FakeGit::default();
        let variable = |name: &str| (name == "HOME").then(|| home.into());
        act(&Context::new(&HostFiles, &git, &variable).expect("a context"))
    }

    fn lock_in(home: &Path) -> Result<OwnedFd, AppError> {
        with(home, lock)
    }

    /// The home folder of a test that runs itself again, because a lock belongs to
    /// the whole process.
    const AGAIN: &str = "AGAIN";

    /// Runs one test of this module again, in a process of its own.
    fn again(test: &str, home: &Path) -> Child {
        Command::new(env::current_exe().expect("the tests"))
            .args(["--exact", &format!("gateway::tests::{test}")])
            .env(AGAIN, home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("a start")
    }

    /// Waits for the end of that process, and makes sure that its test passed.
    fn passes(child: Child) {
        let output = child.wait_with_output().expect("an end");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && text.contains("1 passed"),
            "{text}"
        );
    }

    fn mode(path: &Path) -> u32 {
        path.metadata().expect("the path").mode() & 0o777
    }

    /// VERIFIES gateway:one-local-port-per-service
    /// VERIFIES program:state-folder-is-closed
    #[test]
    fn one_gateway_holds_each_real_state_folder() {
        if let Some(home) = env::var_os(AGAIN) {
            let why = lock_in(home.as_ref()).expect_err("a second gateway");
            assert_eq!(why.exit().code(), 69);
            assert!(why.to_string().contains("another gateway is running"));
            assert_eq!(why.next(), "use the running gateway, or end it first");
            assert!(with(home.as_ref(), is_running));
            return;
        }
        let folder = tempfile::tempdir().expect("a folder");
        let [home, other] = ["home", "other"].map(|name| folder.path().join(name));
        fs::create_dir(&home).expect("a folder");
        let first = lock_in(&home).expect("a lock");
        let state = home.join(".local/state/agents-bunker");
        assert_eq!(mode(&state), 0o700);
        assert_eq!(mode(&state.join("gateway.lock")), 0o600);

        // A second home folder with a link to the same state folder.
        fs::create_dir(&other).expect("a folder");
        symlink(home.join(".local"), other.join(".local")).expect("a link");
        for home in [&home, &other] {
            passes(again("one_gateway_holds_each_real_state_folder", home));
        }
        drop(first);
        assert!(!with(&home, is_running));
        assert!(state.join("gateway.lock").exists());
        lock_in(&other).expect("a lock after the end of the first one");
    }

    /// VERIFIES gateway:one-local-port-per-service
    #[test]
    fn a_look_creates_nothing_and_stops_no_start() {
        if let Some(home) = env::var_os(AGAIN) {
            let looks = Path::new(&home).join("looks");
            fs::write(&looks, "").expect("a file");
            while looks.exists() {
                with(home.as_ref(), is_running);
            }
            return;
        }
        let home = tempfile::tempdir().expect("a folder");
        let home = home.path();
        assert!(!with(home, is_running));
        assert_eq!(fs::read_dir(home).expect("the folder").count(), 0);

        let mut other = again("a_look_creates_nothing_and_stops_no_start", home);
        let looks = home.join("looks");
        while !looks.exists() {
            assert!(other.try_wait().expect("the process").is_none());
            thread::sleep(Duration::from_millis(5));
        }
        for _ in 0..1000 {
            lock_in(home).expect("a lock beside a look");
        }
        fs::remove_file(looks).expect("the file");
        passes(other);
    }

    /// VERIFIES gateway:one-local-port-per-service
    #[test]
    fn a_program_that_outlives_its_gateway_holds_no_lock() {
        if let Some(home) = env::var_os(AGAIN) {
            let _lock = lock_in(home.as_ref()).expect("a lock");
            // It ends with the end of its input, which the first process holds.
            let mut program = Command::new("cat").spawn().expect("a program");
            kill_process(getpid(), Signal::KILL).expect("a signal");
            program.wait().expect("no end before the signal");
        }
        let home = tempfile::tempdir().expect("a folder");
        let mut gateway = again(
            "a_program_that_outlives_its_gateway_holds_no_lock",
            home.path(),
        );
        let mut input = gateway.stdin.take().expect("the input");
        let mut output = gateway.stdout.take().expect("the output");
        let end = gateway.wait().expect("an end");
        assert_eq!(end.signal(), Some(Signal::KILL.as_raw()));
        assert!(!with(home.path(), is_running));
        lock_in(home.path()).expect("a lock beside the program");
        input.write_all(b"still here").expect("a program that runs");
        drop(input);
        let mut text = String::new();
        output.read_to_string(&mut text).expect("its text");
        assert!(text.contains("still here"), "{text}");
    }

    /// VERIFIES program:state-folder-is-closed
    #[test]
    fn a_state_folder_that_cannot_be_there_is_named() {
        for (link, target, named) in [
            // The link leads to nothing, or to a file.
            (".local/state", "none", ".local/state"),
            (".local/state/agents-bunker", "none/deep", ".local/state"),
            (".local/state/agents-bunker", "file", "gateway.lock"),
            (
                ".local/state/agents-bunker/gateway.lock",
                "file",
                "gateway.lock",
            ),
        ] {
            let folder = tempfile::tempdir().expect("a folder");
            let home = folder.path().canonicalize().expect("a real folder");
            fs::write(home.join("file"), "text").expect("a file");
            let link = home.join(link);
            fs::create_dir_all(link.parent().expect("a folder")).expect("a folder");
            symlink(home.join(target), &link).expect("a link");
            let why = lock_in(&home).expect_err("a stop");
            assert_eq!(why.exit().code(), 69, "{why}");
            assert!(why.to_string().contains(named), "{why}");
            assert!(!home.join("none").exists(), "{why}");
        }
    }

    /// VERIFIES gateway:one-local-port-per-service
    #[test]
    fn a_port_of_another_program_stops_no_other_service() {
        const FOLDER: &str = "/h/.config/agents-bunker";
        // A program that another test starts can inherit a port, and hold it for a moment.
        if env::var_os(AGAIN).is_none() {
            let name = "a_port_of_another_program_stops_no_other_service";
            return passes(again(name, "/h".as_ref()));
        }
        // The system picks each port, and the test frees all except the first. With one
        // address, no number comes twice, and the configuration takes none twice.
        let every = [(); 5].map(|()| {
            std::net::TcpListener::bind((Ipv4Addr::new(127, 0, 0, 2), 0)).expect("a port")
        });
        let mut ports = every
            .each_ref()
            .map(|it| it.local_addr().expect("an address"));
        ports[1].set_ip(Ipv4Addr::new(127, 0, 0, 3).into());
        let [taken, free @ ..] = every;
        drop(free);
        let service = |head: &str| {
            format!(
                "version = 1\ndescription = \"A service\"\nport = 20001\n{head}\
                test = {{ method = \"GET\", path = \"/\", status = 200 }}\nrules = []\n\
                actions.read = {{ default = true, listed_only = false, covers = \"Each read\" }}\n\
                credential = {{ header = \"X-Key\", form = \"{{token}}\" }}\n"
            )
        };
        let mut config = "version = 1\n".to_owned();
        let mut files = FakeFiles::default();
        let named = "url = \"http://127.0.0.1:1\"\nlocal_host = \"127.0.0.3\"\n";
        for (index, (name, head, more)) in [
            // The first service by name, so that a stop there closes each other one.
            ("busy", "url = \"http://127.0.0.1:1\"\n", ""),
            ("named", named, ""),
            ("quiet", named, "client_settings = false\n"),
            ("secure", "url = \"https://demo.example\"\n", ""),
            ("command", named, "token = { command = \"true\" }\n"),
        ]
        .into_iter()
        .enumerate()
        {
            let port = ports[index].port();
            config.extend([
                "[services.",
                name,
                "]\nport = ",
                &port.to_string(),
                "\n",
                more,
            ]);
            files = files.with(&format!("{FOLDER}/services/{name}.toml"), service(head));
        }
        let files = files.with(&format!("{FOLDER}/config.toml"), config);
        let git = FakeGit::default();
        let variable = |name: &str| (name == "HOME").then(|| "/h".into());
        let context = Context::new(&files, &git, &variable).expect("a context");
        let loaded = load(&context).map_err(|why| why.problems);
        let loaded = loaded.expect("a configuration");

        let runtime = Builder::new_current_thread().enable_all().build();
        let runtime = runtime.expect("a runtime");
        open(&runtime, &context, &loaded);

        let answers = |address: SocketAddr| TcpStream::connect(address).is_ok();
        assert_eq!(ports.map(answers), [true, true, true, true, false]);
        taken.set_nonblocking(true).expect("a listener");
        assert!(
            taken.accept().is_ok(),
            "the port of another program is open"
        );
    }
}

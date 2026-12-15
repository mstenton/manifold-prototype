//! Private §15 experiment only. scripts/audio-private --confinement <this binary>
use manifold_integrator::Integrator;
use manifold_integrator_sandbox::{Codec, Manifest, Remote, serve};
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse, Unavailable,
};
use pipewire as pw;
use pw::spa::{
    param::ParamType,
    pod::{Object, Pod, Property, Value, serialize::PodSerializer},
};
use std::{
    cell::{Cell, RefCell},
    io::Cursor,
    os::unix::{
        fs::FileTypeExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    rc::Rc,
    time::{Duration, Instant},
};

fn inspect(mute: Option<bool>) -> Result<bool, Unavailable> {
    let fail = |_| Unavailable::Failed;
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None).map_err(fail)?;
    // The stock client config conditionally loads factories. Registry, node
    // Props and settings metadata need no local node or device factories.
    let properties = pw::properties::properties! {
        "module.client-node" => "false",
        "module.client-device" => "false",
        "module.adapter" => "false",
        "module.session-manager" => "false",
    };
    let context = pw::context::ContextRc::new(&main, Some(properties)).map_err(fail)?;
    let core = context.connect_rc(None).map_err(fail)?;
    let registry = core.get_registry_rc().map_err(fail)?;
    let nodes = Rc::new(RefCell::new(Vec::new()));
    let found = nodes.clone();
    let settings = Rc::new(Cell::new(false));
    let observed = settings.clone();
    let metadata = Rc::new(RefCell::new(Vec::new()));
    let keep = metadata.clone();
    let weak = registry.downgrade();
    let _globals = registry
        .add_listener_local()
        .global(move |global| {
            let Some(props) = global.props.as_ref() else {
                return;
            };
            let Some(registry) = weak.upgrade() else {
                return;
            };
            if global.type_ == pw::types::ObjectType::Node
                && props.get("node.name") == Some("manifold_fixture")
                && props.get("media.class") == Some("Audio/Sink")
            {
                found
                    .borrow_mut()
                    .push(registry.bind::<pw::node::Node, _>(global));
            }
            if global.type_ == pw::types::ObjectType::Metadata
                && props.get("metadata.name") == Some("sm-settings")
                && let Ok(proxy) = registry.bind::<pw::metadata::Metadata, _>(global)
            {
                let seen = observed.clone();
                let listener = proxy
                    .add_listener_local()
                    .property(move |subject, key, _, value| {
                        if subject == 0
                            && key == Some("node.stream.restore-props")
                            && value.is_some()
                        {
                            seen.set(true);
                        }
                        0
                    })
                    .register();
                keep.borrow_mut().push((listener, proxy));
            }
        })
        .register();
    let start = Instant::now();
    let sync = || {
        let pending = core.sync(0).map_err(fail)?;
        let done = Rc::new(Cell::new(false));
        let ready = done.clone();
        let _listener = core
            .add_listener_local()
            .done(move |id, seq| {
                if id == pw::core::PW_ID_CORE && seq == pending {
                    ready.set(true);
                }
            })
            .register();
        while !done.get() {
            if start.elapsed() > Duration::from_millis(300) {
                return Err(Unavailable::Failed);
            }
            main.loop_()
                .iterate(pw::loop_::Timeout::Finite(Duration::from_millis(10)));
        }
        Ok(())
    };
    // First fence discovers the globals. The second covers bindings and writes.
    sync()?;
    {
        let nodes = nodes.borrow();
        let [Ok(node)] = nodes.as_slice() else {
            return Err(Unavailable::Failed);
        };
        if let Some(value) = mute {
            let props = Value::Object(Object {
                type_: pw::spa::sys::SPA_TYPE_OBJECT_Props,
                id: ParamType::Props.as_raw(),
                properties: vec![Property::new(
                    pw::spa::sys::SPA_PROP_mute,
                    Value::Bool(value),
                )],
            });
            let (bytes, _) = PodSerializer::serialize(Cursor::new(Vec::new()), &props).unwrap();
            node.set_param(
                ParamType::Props,
                0,
                Pod::from_bytes(bytes.get_ref()).unwrap(),
            );
        }
    }
    sync()?;
    Ok(settings.get())
}

struct Probe(PathBuf);

impl Integrator for Probe {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("inspect".into()), RequestKind("mute".into())]
    }
    fn source(&self, req: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let op = req.payload.downcast_ref::<String>().unwrap();
        let answer = match op.as_str() {
            "die" => std::process::exit(7),
            "deny" => {
                assert!(std::fs::read_dir(&self.0).is_err());
                for name in ["unrelated", "pipewire-0-manager"] {
                    assert_eq!(
                        UnixStream::connect(self.0.join(name)).unwrap_err().kind(),
                        std::io::ErrorKind::PermissionDenied
                    );
                }
                true
            }
            "socket" => UnixStream::connect(self.0.join("pipewire-0")).is_ok(),
            "inspect" => inspect(None)?,
            _ => return Err(Unavailable::Failed),
        };
        Ok(SourceResponse {
            payload: Box::new(answer),
        })
    }
    fn invoke(&self, req: &InvocationRequest) -> Result<Outcome, Unavailable> {
        inspect(Some(*req.payload.downcast_ref::<bool>().unwrap()))?;
        Ok(Outcome::Succeeded)
    }
}

fn codecs() -> Vec<Codec> {
    vec![
        Codec::new::<String, bool>("inspect"),
        Codec::invoke::<bool>("mute"),
    ]
}

fn worker(runtime: PathBuf) {
    let socket = runtime.join("pipewire-0");
    let manifest = Manifest {
        read: [
            "/usr/share/pipewire/client.conf",
            "/usr/lib/pipewire-0.3/libpipewire-module-protocol-native.so",
            "/usr/lib/pipewire-0.3/libpipewire-module-metadata.so",
            "/usr/lib/spa-0.2/support/libspa-support.so",
            "/usr/lib/libm.so.6",
        ]
        .map(PathBuf::from)
        .into(),
        sockets: socket
            .symlink_metadata()
            .ok()
            .filter(|s| s.file_type().is_socket())
            .map(|_| socket)
            .into_iter()
            .collect(),
        ..Default::default()
    };
    serve(Box::new(Probe(runtime)), codecs(), &manifest).unwrap();
}

fn launch() -> Remote {
    let exe = std::env::current_exe().unwrap();
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap();
    Remote::start(
        move || {
            let mut cmd = Command::new(&exe);
            cmd.env_clear()
                .env("XDG_RUNTIME_DIR", &runtime)
                .arg("worker");
            cmd
        },
        codecs(),
    )
    .unwrap()
}

fn ask(remote: &Remote, op: &str) -> Result<bool, Unavailable> {
    remote
        .source(&SourceRequest {
            kind: RequestKind("inspect".into()),
            payload: Box::new(op.to_owned()),
        })
        .map(|r| *r.payload.downcast::<bool>().unwrap())
}

struct Service(Child);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn until(mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "private service timed out"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn observed_mute() -> Option<bool> {
    let read = Command::new("timeout")
        .args(["2", "wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .unwrap();
    let text = String::from_utf8(read.stdout).ok()?;
    (read.status.success() && text.starts_with("Volume:")).then(|| text.contains("[MUTED]"))
}

fn backend(runtime: &Path) -> (Service, Service) {
    let server = Service(Command::new("pipewire").spawn().unwrap());
    until(|| UnixStream::connect(runtime.join("pipewire-0")).is_ok());
    // A sink alone must not look like a settings service.
    assert_eq!(ask(&launch(), "inspect"), Ok(false));
    let policy = Service(
        Command::new("wireplumber")
            .args(["-p", "private"])
            .spawn()
            .unwrap(),
    );
    until(|| {
        Command::new("timeout")
            .args(["2", "wpctl"])
            .args(["settings", "node.stream.restore-props"])
            .output()
            .unwrap()
            .stdout
            .starts_with(b"Value:")
    });
    until(|| observed_mute() == Some(false));
    (policy, server)
}

fn main() {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    assert!(runtime.starts_with("/tmp") && runtime.to_str().unwrap().starts_with("/tmp/mf-audio-"));
    if std::env::args().nth(1).as_deref() == Some("worker") {
        return worker(runtime);
    }
    assert_eq!(
        runtime,
        PathBuf::from(std::env::var_os("HOME").unwrap()).join("run")
    );
    let _other = UnixListener::bind(runtime.join("unrelated")).unwrap();
    let absent = launch();
    assert_eq!(ask(&absent, "socket"), Ok(false));
    assert!(ask(&absent, "inspect").is_err());
    let services = backend(&runtime);
    assert_eq!(ask(&absent, "socket"), Ok(false));
    drop(absent);
    let start = Instant::now();
    let remote = launch();
    println!("hello_us {}", start.elapsed().as_micros());
    assert_eq!(ask(&remote, "inspect"), Ok(true));
    println!("settings_us {}", start.elapsed().as_micros());
    assert_eq!(ask(&remote, "deny"), Ok(true));
    for mute in [true, false] {
        let start = Instant::now();
        assert!(matches!(
            remote.invoke(&InvocationRequest {
                kind: RequestKind("mute".into()),
                payload: Box::new(mute)
            }),
            Ok(Outcome::Succeeded)
        ));
        println!("mute_{mute}_us {}", start.elapsed().as_micros());
        // A protocol fence acknowledges processing. Policy and observed
        // state may settle later. Only repeat the independent observation.
        until(|| observed_mute() == Some(mute));
        println!("observed_{mute}_us {}", start.elapsed().as_micros());
    }
    let restart = Instant::now();
    drop(services);
    assert!(ask(&remote, "inspect").is_err());
    let _replacement = backend(&runtime);
    println!("backend_us {}", restart.elapsed().as_micros());
    assert_eq!(ask(&remote, "socket"), Ok(false));
    assert!(ask(&remote, "inspect").is_err());
    let fresh = Instant::now();
    assert_eq!(ask(&launch(), "inspect"), Ok(true));
    println!("fresh_us {}", fresh.elapsed().as_micros());
    let start = Instant::now();
    assert!(ask(&remote, "die").is_err());
    until(|| ask(&remote, "inspect") == Ok(true));
    println!("remote_restart_us {}", start.elapsed().as_micros());
    assert_eq!(ask(&remote, "deny"), Ok(true));
}

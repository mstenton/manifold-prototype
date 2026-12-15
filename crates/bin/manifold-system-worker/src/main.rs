//! System sampler. Only kernel files are readable, no program execution (§15).
fn main() {
    let result = manifold_integrator_sandbox::serve_reader(
        || Box::new(manifold_integrator_system::SystemIntegrator::new()),
        vec!["/proc".into(), "/sys".into()],
    );
    if let Err(error) = result {
        eprintln!("manifold-system-worker: {error}");
        std::process::exit(1);
    }
}

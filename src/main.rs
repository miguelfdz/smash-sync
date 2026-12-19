use clap::Parser;
use smash_sync::*;
fn main() {
    let opts = Options::parse();
    let log = |x: String| println!("{x}");
    if opts.detect {
        detect(&opts.label, &log);
        return;
    }
    if let Err(e) = run(&opts, None, &log) {
        eprintln!("Operación detenida: {e:#}");
        std::process::exit(1);
    }
}

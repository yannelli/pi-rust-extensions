//! `daemon` commands and the extension on stdin and stdout, for the tests that do not build the
//! `pi-rust-ext` dispatcher. Call it as `daemon daemon COMMAND`.

fn main() -> std::process::ExitCode {
    pi_ext_daemon::main()
}

fn main() {
    dustbunny_cli::reset_sigpipe();
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    std::process::exit(dustbunny_cli::run_from_args(&args));
}

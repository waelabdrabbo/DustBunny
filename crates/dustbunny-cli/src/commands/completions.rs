use clap::CommandFactory;
use clap_complete::generate;

pub fn run(shell: clap_complete::Shell) -> dustbunny_core::Result<i32> {
    let mut command = crate::Cli::command();
    let name = "dustbunny";
    generate(shell, &mut command, name, &mut std::io::stdout());
    Ok(0)
}

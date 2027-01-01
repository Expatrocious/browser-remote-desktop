use anyhow::{Result, bail};
use remote_desktop::serve::{self, Places, login};

const HELP: &str = "remote-desktop: your desktop in any browser

  remote-desktop serve                 show this desktop (the service does that)
  remote-desktop password              choose the password
  remote-desktop password --generate   let one be made up";

fn main() {
    if let Err(e) = run() {
        eprintln!("{e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["serve"] => {
            // The chip's encoder gives a picture back as soon as it is done. Its driver only reads this when it starts,
            // and nobody else runs yet.
            unsafe { std::env::set_var("AMD_DEBUG", "lowlatencyenc") };
            tokio::runtime::Builder::new_multi_thread().worker_threads(3).enable_all().build()?.block_on(serve::run(Places::usual()))
        }
        ["password"] => login::ask_for_password(&Places::usual().password, false),
        ["password", "--generate"] => login::ask_for_password(&Places::usual().password, true),
        ["--version"] => {
            println!("remote-desktop {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [] | ["help" | "--help" | "-h"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => bail!("{HELP}"),
    }
}

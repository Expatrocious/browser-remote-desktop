use anyhow::{Result, bail};
use remote_desktop::serve::{self, Places, login};
use remote_desktop::{check, tool, util::say};

const HELP: &str = "remote-desktop: your desktop in any browser

  remote-desktop serve                 show this desktop (the service does that)
  remote-desktop password              choose the password
  remote-desktop password --generate   let one be made up
  remote-desktop check                 what works on this computer, and what is missing
  remote-desktop status                who is connected
  remote-desktop publish WHO           who can reach it: private, public, off or status

For programs on this computer (places in units of the desktop, as the window manager tells them):
  remote-desktop click X Y | rclick X Y | dclick X Y | move X Y | scroll X Y NOTCHES | drag X1 Y1 X2 Y2
  remote-desktop key ctrl+l Return ... | type TEXT";

fn main() {
    if let Err(e) = run() {
        eprintln!("{e:#}");
        std::process::exit(1);
    }
}

/// The chip's encoder gives a picture back as soon as it is done. Its driver only reads this when it starts.
fn quick_chip() {
    // (nobody else runs yet)
    unsafe { std::env::set_var("AMD_DEBUG", "lowlatencyenc") };
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["serve"] => {
            quick_chip();
            tokio::runtime::Builder::new_multi_thread().worker_threads(3).enable_all().build()?.block_on(serve::run(Places::usual()))
        }
        ["password"] => login::ask_for_password(&Places::usual().password, false),
        ["password", "--generate"] => login::ask_for_password(&Places::usual().password, true),
        ["check"] => {
            quick_chip();
            check::run()
        }
        ["status"] => tool::status(),
        ["publish"] => tool::publish("status"),
        ["publish", who] => tool::publish(who),
        ["key", ref names @ ..] if !names.is_empty() => tool::keys(names),
        ["type", words] => tool::text(words),
        [what @ ("click" | "rclick" | "dclick" | "move" | "scroll" | "drag"), ref rest @ ..] => tool::pointer(what, rest),
        ["--version"] => {
            say(&format!("remote-desktop {}", env!("CARGO_PKG_VERSION")));
            Ok(())
        }
        [] | ["help" | "--help" | "-h"] => {
            say(HELP);
            Ok(())
        }
        _ => bail!("{HELP}"),
    }
}

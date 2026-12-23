use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 4 {
        eprintln!("usage: fence-root <user> <box> <session> <profile-root>");
        return ExitCode::from(2);
    }
    let session: u32 = match args[2].parse() {
        Ok(s) => s,
        Err(_) => {
            eprintln!("bad session: {:?}", args[2]);
            return ExitCode::from(2);
        }
    };
    match fence_root::plan(&args[0], &args[1], session, &args[3]) {
        Ok(p) => {
            print!("{}", p.render());
            println!("gaps {}", p.gaps().len());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

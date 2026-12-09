use twenty_copy::config::{self, Command};

#[tokio::main]
async fn main() {
    let command = match config::parse(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("twenty-copy: {e}\n\n{}", config::USAGE);
            std::process::exit(2);
        }
    };
    let (opts, verify) = match command {
        Command::Copy(o) => (o, false),
        Command::Verify(o) => (o, true),
    };
    let code = if verify {
        match twenty_copy::verify::verify(&opts).await {
            Ok(out) => {
                println!("{}", out.render());
                i32::from(!out.ok())
            }
            Err(e) => {
                eprintln!("twenty-copy: {e}");
                2
            }
        }
    } else {
        match twenty_copy::run(&opts).await {
            Ok(report) => {
                println!("{}", report.render());
                if let Some(path) = &opts.report
                    && let Err(e) = std::fs::write(path, report.to_json())
                {
                    eprintln!("twenty-copy: could not write the report: {e}");
                    std::process::exit(2);
                }
                0
            }
            Err(e) => {
                eprintln!("twenty-copy: {e}");
                2
            }
        }
    };
    std::process::exit(code);
}

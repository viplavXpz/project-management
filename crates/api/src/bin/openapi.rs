//! Prints the OpenAPI document to stdout; `npm run gen:api` turns it into TypeScript types.

fn main() {
    match serde_json::to_string_pretty(&api::openapi::build()) {
        Ok(json) => println!("{json}"),
        Err(e) => {
            eprintln!("could not serialise the OpenAPI document: {e}");
            std::process::exit(1);
        }
    }
}

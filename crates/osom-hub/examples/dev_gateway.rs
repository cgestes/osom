//! Let the local dev launchers use the same settings migration and token store as the app.
//!
//! `dev_gateway GATEWAY [--web-origin ORIGIN]…` prints where the dev
//! profile keeps its token for GATEWAY, then, for each ORIGIN, the origin
//! and the `localStorage` key a page there reads its token from.
#[cfg(all(not(target_arch = "wasm32"), debug_assertions))]
fn main() -> Result<(), String> {
    use osom_hub::{Endpoints, token, web_token_key};
    use std::io::Read;

    std::env::var_os("OSOM_CONFIG")
        .filter(|p| !p.is_empty())
        .ok_or("Set OSOM_CONFIG to the dev profile")?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        // `--seed GATEWAY` has an odd number of options: the next arm.
        [gateway, origins @ ..] if origins.len() % 2 == 0 => {
            let mut keys = Vec::new();
            for pair in origins.chunks(2) {
                let [flag, origin] = pair else { unreachable!() };
                if flag != "--web-origin" {
                    return Err(format!("Expected --web-origin, not {flag}"));
                }
                // The page's gateway is `/_zeroclaw` on its own origin.
                let site = Endpoints::new("", &format!("{origin}/_zeroclaw"), "").account()?;
                keys.push(format!("{origin}\t{}", web_token_key(&site)));
            }
            let endpoints = Endpoints::load()?;
            if !endpoints.uses_gateway(gateway) {
                return Err("The configured gateway differs from the dev proxy's gateway".into());
            }
            println!("{}", token::location(&endpoints.account()?));
            for line in keys {
                println!("{line}");
            }
        }
        [flag, gateway] if flag == "--seed" => {
            let mut pairing = String::new();
            std::io::stdin()
                .read_to_string(&mut pairing)
                .map_err(|e| e.to_string())?;
            if pairing.trim().is_empty() {
                return Err("Missing dev pairing".into());
            }
            let endpoints = Endpoints {
                comment_agent: "scribe_personal".into(),
                ..Endpoints::new("personal", gateway, "personal")
            };
            endpoints.save()?;
            token::store(&endpoints.account()?, &pairing)?;
        }
        _ => return Err("Expected GATEWAY [--web-origin ORIGIN]… or --seed GATEWAY".into()),
    }
    Ok(())
}

#[cfg(any(target_arch = "wasm32", not(debug_assertions)))]
fn main() {
    panic!("The dev launcher requires a native debug build");
}

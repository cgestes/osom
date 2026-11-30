//! Let the local dev launchers use the same settings migration and token store as the app.
//!
//! `dev_gateway GATEWAY [ORIGIN]…` prints where the dev profile keeps its
//! token for GATEWAY, then, for each ORIGIN, the origin and the
//! `localStorage` key a page there reads its token from.
//! `dev_gateway --seed GATEWAY` stores the pairing read from stdin.
#[cfg(all(not(target_arch = "wasm32"), debug_assertions))]
fn main() -> Result<(), String> {
    use osom_hub::{Endpoints, token, web_token_key};
    use std::io::Read;

    std::env::var_os("OSOM_CONFIG")
        .filter(|p| !p.is_empty())
        .ok_or("Set OSOM_CONFIG to the dev profile")?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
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
        [gateway, origins @ ..] => {
            // A page's gateway is `/_zeroclaw` on its own origin.
            let keys = origins
                .iter()
                .map(|origin| {
                    let site = Endpoints::new("", &format!("{origin}/_zeroclaw"), "").account()?;
                    Ok(format!("{origin}\t{}", web_token_key(&site)))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let endpoints = Endpoints::load()?;
            if !endpoints.uses_gateway(gateway) {
                return Err("The configured gateway differs from the dev proxy's gateway".into());
            }
            println!("{}", token::location(&endpoints.account()?));
            for line in keys {
                println!("{line}");
            }
        }
        _ => return Err("Expected GATEWAY [ORIGIN]… or --seed GATEWAY".into()),
    }
    Ok(())
}

#[cfg(any(target_arch = "wasm32", not(debug_assertions)))]
fn main() {
    panic!("The dev launcher requires a native debug build");
}

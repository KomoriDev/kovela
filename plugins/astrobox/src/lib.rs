wit_bindgen::generate!({
    path: "wit",
    world: "psys-world-v5",
    generate_all,
});

use exports::astrobox::psys_web_v5::backend::{EventType, Guest};
use serde::Deserialize;

mod activation;
mod device;
mod identity;
mod net;
mod offline;
mod rank;
mod web;

use activation::{host_install_id_bounded, server_origin, with_deadline};

struct Kovela;
export!(Kovela);

#[derive(Deserialize)]
struct Timer {
    payload: String,
}

impl Guest for Kovela {
    async fn on_load() -> Result<(), String> {
        rank::init();
        activation::init();
        Ok(())
    }

    async fn on_event(kind: EventType, payload: String) {
        match kind {
            EventType::InterconnectMessage => device::receive(&payload).await,
            EventType::DeviceAction => device::changed(&payload),
            EventType::Timer => {
                let Ok(timer) = serde_json::from_str::<Timer>(&payload) else { return };
                if let Some(job) = timer.payload.strip_prefix("rank:") {
                    rank::on_timer(job).await;
                } else {
                    activation::on_timer(&timer.payload).await;
                }
            }
            _ => {}
        }
    }

    async fn on_web_request(method: String, payload: String) -> Result<String, String> {
        web::request(&method, &payload)
    }
}

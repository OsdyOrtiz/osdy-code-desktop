//! Spanish text of Configuration › Remote access (Osdy Code Go).

pub(super) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        "Remote access" => "Acceso remoto",
        "Follow your agents from Osdy Code Go" => "Seguí a tus agentes desde Osdy Code Go",
        "Listen for Osdy Code Go" => "Escuchar a Osdy Code Go",
        "Osdy Code Go connects through Tailscale: this computer listens only on its Tailscale address, never on your network or the internet." => {
            "Osdy Code Go se conecta por Tailscale: esta computadora escucha solo en su dirección de Tailscale, nunca en tu red ni en internet."
        }
        "Nothing is listening." => "No hay nada escuchando.",
        "Looking for Tailscale…" => "Buscando Tailscale…",
        "Listening on" => "Escuchando en",
        "Couldn't listen on" => "No se pudo escuchar en",
        "Tailscale isn't installed on this computer. Install it and sign in." => {
            "Tailscale no está instalado en esta computadora. Instalalo e iniciá sesión."
        }
        "Couldn't ask Tailscale" => "No se pudo consultar a Tailscale",
        "Tailscale isn't connected" => "Tailscale no está conectado",
        "Tailscale has no IPv4 address for this computer." => {
            "Tailscale no tiene una dirección IPv4 para esta computadora."
        }
        "Tailscale answered something unexpected." => "Tailscale respondió algo inesperado.",
        "Looking again every 30 seconds." => "Se vuelve a buscar cada 30 segundos.",
        "Pair a phone" => "Vincular un teléfono",
        "Scan it with Osdy Code Go. The code works once and expires in 2 minutes." => {
            "Escanealo con Osdy Code Go. El código se puede usar una sola vez y vence en 2 minutos."
        }
        "Cancel" => "Cancelar",
        "{name} ({platform}) wants to pair with this computer." => {
            "{name} ({platform}) quiere vincularse con esta computadora."
        }
        "Allow" => "Permitir",
        "Deny" => "Denegar",
        "Paired phones" => "Teléfonos vinculados",
        "Revoke" => "Revocar",
        "Android" => "Android",
        "iOS" => "iOS",
        _ => return None,
    })
}

//! Spanish text of Configuration › Devices and push notifications (Osdy Code Go).

pub(super) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        "finished" => "terminó",
        "Remote access" => "Acceso remoto",
        "Follow your agents from Osdy Code Go" => "Seguí a tus agentes desde Osdy Code Go",
        "Listen for Osdy Code Go" => "Escuchar a Osdy Code Go",
        "Osdy Code Go connects through Tailscale: this computer listens only on its Tailscale address, never on your network or the internet." => {
            "Osdy Code Go se conecta por Tailscale: esta computadora escucha solo en su dirección de Tailscale, nunca en tu red ni en internet."
        }
        "Connect through" => "Conectar por",
        "Tailscale" => "Tailscale",
        "Local network" => "Red local",
        "The connection isn't encrypted: anyone on this network could capture a phone's key and control this computer. Use it only on a network you trust." => {
            "La conexión no está cifrada: cualquiera en esta red podría capturar la clave de un teléfono y controlar esta computadora. Usala solo en una red de confianza."
        }
        "Looking for this computer's local address…" => {
            "Buscando la dirección local de esta computadora…"
        }
        "Couldn't find this computer's local network address." => {
            "No se encontró la dirección de red local de esta computadora."
        }
        "Internet" => "Internet",
        "Relay link" => "Enlace del puente",
        "That isn't a relay link. Paste it whole, exactly as you got it." => {
            "Eso no es un enlace del puente. Pegalo entero, tal como te llegó."
        }
        "Saved link: {host}. To change it, paste another one." => {
            "Enlace guardado: {host}. Para cambiarlo, pegá otro."
        }
        "Everything you send is encrypted between your phone and this computer. The relay and whoever runs it can't read it; they only see IP addresses, times and sizes. Each computer keeps one phone." => {
            "Todo lo que enviás va cifrado entre tu teléfono y esta computadora. El puente y quien lo administra no pueden leerlo; solo ven direcciones IP, horarios y tamaños. Cada computadora mantiene un solo teléfono."
        }
        "A paired phone can run commands on this computer from anywhere. If you lose it, revoke it below." => {
            "Un teléfono vinculado puede ejecutar comandos en esta computadora desde cualquier lugar. Si lo perdés, revocalo más abajo."
        }
        "Install a version of Osdy Code Go that supports the internet route. It needs no VPN and no shared network." => {
            "Instalá una versión de Osdy Code Go que admita la conexión por internet. No necesita VPN ni compartir la red."
        }
        "Your phone is connected now. To pair another one, close Osdy Code Go on it or revoke it below." => {
            "Tu teléfono está conectado ahora. Para vincular otro, cerrá Osdy Code Go en ese teléfono o revocalo más abajo."
        }
        "Paste your relay link below to connect over the internet." => {
            "Pegá abajo tu enlace del puente para conectar por internet."
        }
        "Connecting to the relay…" => "Conectando con el puente…",
        "Ready: waiting for your phone." => "Listo: esperando a tu teléfono.",
        "Your phone is connected over the internet." => "Tu teléfono está conectado por internet.",
        "The relay didn't accept this link's key. Ask whoever runs the relay for the current link and paste it below." => {
            "El puente no aceptó la clave de este enlace. Pedile el enlace actual a quien administra el puente y pegalo abajo."
        }
        "Can't reach the relay. Check your internet connection; it keeps trying." => {
            "No se puede llegar al puente. Revisá tu conexión a internet; se sigue intentando."
        }
        "Couldn't use this computer's password store ({error}). Turn Osdy Code Go off and on to try again." => {
            "No se pudo usar el almacén de contraseñas de esta computadora ({error}). Apagá y prendé Osdy Code Go para volver a intentar."
        }
        "Over the internet this computer keeps one phone: if you allow this one, the one you paired before is revoked." => {
            "Por internet esta computadora mantiene un solo teléfono: si permitís este, se revoca el que vinculaste antes."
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
        "Follow your agents from your phone." => "Seguí a tus agentes desde tu teléfono.",
        "Starting" => "Iniciando",
        "Online" => "En línea",
        "Install Osdy Code Go and join the same Tailscale network." => {
            "Instalá Osdy Code Go y conectate a la misma red de Tailscale."
        }
        "Install Osdy Code Go and join the same Wi-Fi or network as this computer." => {
            "Instalá Osdy Code Go y conectate al mismo Wi-Fi o red que esta computadora."
        }
        "Press Pair a phone to show a one-time code." => {
            "Tocá Vincular un teléfono para mostrar un código de un solo uso."
        }
        "Scan it from your phone and allow it on this computer." => {
            "Escanealo desde tu teléfono y permitilo en esta computadora."
        }
        "Turn on Osdy Code Go first." => "Primero activá Osdy Code Go.",
        "Get the APK on your phone" => "Bajar el APK al teléfono",
        "Hide the APK code" => "Ocultar el código del APK",
        "Scan with your phone's camera" => "Escaneá con la cámara del teléfono",
        "It opens the latest Osdy Code Go release on GitHub: download the APK there." => {
            "Abre la última versión de Osdy Code Go en GitHub: descargá el APK desde ahí."
        }
        "Osdy Code Go for Android, latest release" => "Osdy Code Go para Android, última versión",
        "Scan with Osdy Code Go" => "Escaneá con Osdy Code Go",
        "Waiting for the phone…" => "Esperando al teléfono…",
        "Waiting for your answer…" => "Esperando tu respuesta…",
        "No paired phones yet." => "Todavía no hay teléfonos vinculados.",
        "{count} paired" => "{count} vinculados",
        "Paired on {date}" => "Vinculado el {date}",
        "Pair this phone?" => "¿Vincular este teléfono?",
        "Allow it only if it's your phone. You can revoke it later in Paired phones." => {
            "Permitilo solo si es tu teléfono. Podés revocarlo después en Teléfonos vinculados."
        }
        "Android" => "Android",
        "iOS" => "iOS",
        _ => return None,
    })
}

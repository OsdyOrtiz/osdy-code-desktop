//! Spanish text of the Database screen's assistant.

pub(super) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        // The card.
        "helps with your queries; you run them" => "te ayuda con tus consultas; tú las ejecutas",
        "It sees the structure and your script. Rows only if you share them." => {
            "Ve la estructura y tu script. Las filas, solo si las compartes."
        }
        "Ask about this database, or for a query. It writes in the editor and never runs anything: you do. What it reads is sent to your model's provider." => {
            "Pregunta sobre esta base de datos o pide una consulta. Escribe en el editor y nunca ejecuta nada: eso lo haces tú. Lo que lee se envía al proveedor de tu modelo."
        }
        "Which tables are related to the one in my script?" => {
            "¿Qué tablas se relacionan con la de mi script?"
        }
        "Write a query with the ten customers who bought the most this year" => {
            "Escribe una consulta con los diez clientes que más compraron este año"
        }
        "Explain what my script does, and whether it can be faster" => {
            "Explica qué hace mi script y si puede ser más rápido"
        }
        "Help me write an UPDATE I can check before I keep it" => {
            "Ayúdame a escribir un UPDATE que pueda revisar antes de confirmarlo"
        }
        "The assistant changed the script of “{name}”. {undo} in the editor undoes it." => {
            "El asistente cambió el script de «{name}». Con {undo} en el editor se deshace."
        }
        // Sharing.
        "It can read {rows} of result {number}, and the messages." => {
            "Puede leer {rows} del resultado {number}, y los mensajes."
        }
        "It can read {rows} of result {number}." => "Puede leer {rows} del resultado {number}.",
        "It can read the messages." => "Puede leer los mensajes.",
        "It doesn't see rows or messages." => "No ve las filas ni los mensajes.",
        "Share result" => "Compartir resultado",
        "Share messages" => "Compartir mensajes",
        "Stop sharing" => "Dejar de compartir",
        // What it can't do.
        "This assistant has no commands and runs nothing: write to it in plain words." => {
            "Este asistente no tiene comandos ni ejecuta nada: escríbele con tus palabras."
        }
        "This assistant can't open files or images: paste the text." => {
            "Este asistente no puede abrir archivos ni imágenes: pega el texto."
        }
        "Your usual model isn't available in this chat, which loads no extensions. Choose another one above." => {
            "Tu modelo habitual no está disponible en este chat, que no carga extensiones. Elige otro arriba."
        }
        // Why it didn't start.
        "The assistant couldn't start: {error}" => "No se pudo iniciar el asistente: {error}",
        "This assistant only works with Gentle Shell on this computer, and agents run on {backend}." => {
            "Este asistente solo funciona con Gentle Shell en esta computadora, y los agentes se ejecutan en {backend}."
        }
        "The assistant's own files couldn't be written." => {
            "No se pudieron escribir los archivos propios del asistente."
        }
        "The assistant's session ended before it was ready." => {
            "La sesión del asistente terminó antes de estar lista."
        }
        "The assistant's session didn't answer in time." => {
            "La sesión del asistente no respondió a tiempo."
        }
        "The assistant didn't start: its session doesn't have exactly its own tools ({tools})." => {
            "El asistente no se inició: su sesión no tiene exactamente sus propias herramientas ({tools})."
        }
        "The assistant didn't start: something else is loaded in its session ({sources})." => {
            "El asistente no se inició: hay algo más cargado en su sesión ({sources})."
        }
        "The assistant didn't start: Pi could install packages in its session." => {
            "El asistente no se inició: Pi podría instalar paquetes en su sesión."
        }
        "Ask the assistant" => "Preguntar al asistente",
        "The assistant is working" => "El asistente está trabajando",
        "Database assistant" => "Asistente de base de datos",
        "The assistant can read this. Click to stop sharing it." => {
            "El asistente puede leer esto. Haz clic para dejar de compartirlo."
        }
        "Let the assistant read these rows, which go to your model's provider" => {
            "Dejar que el asistente lea estas filas, que van al proveedor de tu modelo"
        }
        "Let the assistant read these messages, which go to your model's provider" => {
            "Dejar que el asistente lea estos mensajes, que van al proveedor de tu modelo"
        }
        "Share it" => "Compartir",
        _ => return None,
    })
}

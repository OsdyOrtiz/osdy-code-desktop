//! Spanish text of Settings (rail, pages, appearance, general, updates, about).

pub(super) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        "Appearance" => "Apariencia",
        "Reading your Gentle Shell configuration…" => "Leyendo la configuración de Gentle Shell…",
        "Configuration" => "Configuración",
        "Manage Gentle Shell and the desktop experience" => {
            "Configura Gentle Shell y la app de escritorio"
        }
        "Reload and check for updates" => "Recargar y buscar actualizaciones",
        "Find a setting…" => "Buscar un ajuste…",
        "General" => "General",
        "Agents" => "Agentes",
        "Models" => "Modelos",
        "Devices" => "Dispositivos",
        "Integrations" => "Integraciones",
        "Notifications" => "Notificaciones",
        "Updates" => "Actualizaciones",
        "Extensions" => "Extensiones",
        "About" => "Acerca de",
        "Environment and setup" => "Entorno y configuración",
        "Theme and window appearance" => "Tema y apariencia de la ventana",
        "Agent behavior and background work" => {
            "Comportamiento de los agentes y tareas en segundo plano"
        }
        "Model and profile defaults" => "Modelos y perfiles predeterminados",
        "Emulators" => "Emuladores",
        "Emulators, simulators and the browser" => "Emuladores, simuladores y navegador",
        "Companions and external tools" => "Complementos y herramientas externas",
        "Alerts and notification preferences" => "Alertas y preferencias de notificación",
        "Application and tool updates" => "Actualizaciones de la app y las herramientas",
        "Packages and extension management" => "Administración de paquetes y extensiones",
        "Version, license and credits" => "Versión, licencia y créditos",
        "Clear settings search" => "Borrar la búsqueda de ajustes",
        "No matching settings. Try another term." => {
            "No se encontraron ajustes. Prueba otro término."
        }
        "Categories" => "Categorías",
        "Choose a configuration category" => "Elige una categoría de configuración",
        "Category: {category}" => "Categoría: {category}",
        "Setup & requirements" => "Configuración inicial y requisitos",
        "Home" => "Directorio principal",
        "Agent dir" => "Carpeta del agente",
        "Config dir" => "Carpeta de configuración",
        "Launcher" => "Ejecutable",
        "not found" => "No se encontró",
        "Open agent dir" => "Abrir carpeta del agente",
        "Open config dir" => "Abrir carpeta de configuración",
        "Status" => "Estado",
        "Needs attention" => "Requiere atención",
        "Run /gentle:doctor in a session to repair it." => {
            "Ejecuta /gentle:doctor en una sesión para repararlo."
        }
        "Terminal appearance" => "Apariencia de la terminal",
        "Theme (terminal)" => "Tema de la terminal",
        "default" => "predeterminado",
        "Banner" => "Encabezado",
        "pink · rose on · text on" => "pink · rosa activada · texto activado",
        "These values reflect Gentle Shell's terminal configuration. Desktop themes and terminal themes are stored separately." => {
            "Estos valores reflejan la configuración de la terminal de Gentle Shell. Los temas de escritorio y de terminal se guardan por separado."
        }
        "Gentle Shell and Engram" => "Gentle Shell y Engram",
        "Versions" => "Versiones",
        "Waiting for the agent tab to start…" => {
            "Esperando a que se inicie la pestaña del agente…"
        }
        "Checking Gentle Shell for updates…" => "Buscando actualizaciones de Gentle Shell…",
        "Check for updates" => "Buscar actualizaciones",
        "Version" => "Versión",
        "License" => "Licencia",
        "Fork of" => "Derivado de",
        "Author" => "Autor",
        "Head of Development and Innovation · Full-Stack Developer · AI Software Engineer" => {
            "Full-Stack Developer · AI Software Engineer"
        }
        "Website" => "Sitio web",
        "Repository" => "Repositorio",
        "Issues" => "Incidencias",
        "Credits" => "Créditos",
        "Third-party licenses" => "Licencias de terceros",
        "The animated scenes and the Rust crates built into the app keep their own licenses." => {
            "Las escenas animadas y las bibliotecas de Rust incluidas en la app conservan sus propias licencias."
        }
        "Scenes license" => "Licencia de las escenas",
        "Dependencies" => "Dependencias",
        "@{login} on GitHub" => "@{login} en GitHub",
        "Contributors" => "Colaboradores",
        "Panels & tabs" => "Paneles y pestañas",
        "Tabs" => "Pestañas",
        "Horizontal" => "Horizontal",
        "Vertical" => "Vertical",
        "Show" => "Mostrar",
        "Hide" => "Ocultar",
        "Navigator style" => "Estilo del navegador",
        "Expanded" => "Expandido",
        "Icon rail" => "Barra de iconos",
        "Hidden" => "Oculto",
        "Files" => "Archivos",
        "Tabs are always visible at the top or on the left. Files always opens on the right." => {
            "Las pestañas siempre están visibles arriba o a la izquierda. El panel de archivos siempre se abre a la derecha."
        }
        "Composer" => "Redacción de mensajes",
        "Input style" => "Estilo del cuadro de texto",
        "Card" => "Tarjeta",
        "Bar" => "Barra",
        "Prompt" => "Indicador",
        "Pill" => "Cápsula",
        "Soft" => "Redondeado",
        "A floating card with its controls inside; folder and branch below." => {
            "Una tarjeta flotante con los controles dentro y la carpeta y la rama debajo."
        }
        "Docked across the pane: one row of chips, a ↵ key and Stop · esc." => {
            "Anclado de lado a lado: una fila de controles, una tecla ↵ y Detener · esc."
        }
        "A framed ❯ line in the code font over a terminal status strip." => {
            "Una línea con marco y el símbolo ❯ en la fuente de código, sobre una barra de estado de terminal."
        }
        "One rounded pill: attach, text and send on the same line." => {
            "Una cápsula redondeada: adjuntos, texto y envío en la misma línea."
        }
        "A soft rounded box: the text on top, quiet controls and a filled send." => {
            "Un cuadro redondeado con el texto arriba, controles discretos y un botón de envío relleno."
        }
        "Water reminder" => "Recordatorio para beber agua",
        "Active break" => "Pausa activa",
        "Osdy Pal" => "Osdy Pal",
        "Preview, create and share companions" => {
            "Prueba poses, crea y comparte compañeros de trabajo"
        }
        "A companion for the visible tab's agent." => {
            "Un compañero de trabajo para el agente de la pestaña visible."
        }
        "Current companion" => "Compañero de trabajo actual",
        "No companion selected" => "Ningún compañero de trabajo seleccionado",
        "Choose a companion to preview its poses." => {
            "Elige un compañero de trabajo para ver cómo reacciona."
        }
        "Loading preview…" => "Cargando vista previa…",
        "Follow the agent" => "Seguir al agente",
        "States only" => "Solo estados",
        "None" => "Ninguno",
        "Sound" => "Sonido",
        "Use States only or None to hide details when sharing your screen." => {
            "Usa Solo estados o Ninguno para ocultar detalles al compartir pantalla."
        }
        "Editing {detail}" => "Editando {detail}",
        "Editing a file" => "Editando un archivo",
        "Writing {detail}" => "Escribiendo {detail}",
        "Writing a file" => "Escribiendo un archivo",
        "Reading {detail}" => "Leyendo {detail}",
        "Reading a file" => "Leyendo un archivo",
        "Running {detail}" => "Corriendo {detail}",
        "Running a command" => "Ejecutando un comando",
        "Searching \"{detail}\"" => "Buscando \"{detail}\"…",
        "Searching…" => "Buscando…",
        "Looking up {detail}" => "Consultando {detail}",
        "Looking something up" => "Consultando información",
        "Asking {detail}" => "Consultando a {detail}",
        "Asking a helper" => "Consultando a un asistente",
        "Using a tool" => "Usando una herramienta",
        "Something failed: {detail}" => "Algo falló: {detail}",
        "Something failed" => "Algo falló",
        "Waiting for you: {detail}" => "Esperándote: {detail}",
        "Waiting for you in {detail}" => "Te esperan en {detail}",
        "An agent is waiting for you" => "Un agente te espera",
        "Reviewing…" => "Revisando…",
        "At rest" => "En reposo",
        "Working" => "Trabajando",
        "Working in the background" => "Trabajando en segundo plano",
        "Waiting for you" => "Esperándote",
        "With an error" => "Con error",
        "Reviewing" => "Revisando",
        "Pose preview" => "Prueba de pose",
        "Still resting pose" => "Pose fija de reposo",
        "Trying a pose only changes this preview." => {
            "Probar una pose solo cambia esta vista previa."
        }
        "Library" => "Biblioteca",
        "Companions: {count}" => "Compañeros: {count}",
        "{count} companions to add to your library together." => {
            "{count} compañeros para añadir juntos a tu biblioteca."
        }
        "Source: GitHub release ({release})." => "Fuente: publicación en GitHub ({release}).",
        "About {size} MB to download." => "Unos {size} MB de descarga.",
        "Try poses" => "Probar poses",
        "Live companion settings" => "Ajustes del compañero en uso",
        "Imported" => "Importado",
        "Included" => "Incluido",
        "Hide included companion" => "Ocultar compañero de trabajo incluido",
        "Hidden included companions" => "Compañeros de trabajo incluidos ocultos",
        "Show again" => "Volver a mostrar",
        "Import a folder, or make a companion with Codex." => {
            "Importa una carpeta o crea un compañero de trabajo con Codex."
        }
        "Drop a companion folder onto the studio." => {
            "Arrastra al estudio una carpeta de compañero de trabajo."
        }
        "Drop one companion folder at a time." => {
            "Arrastra solo una carpeta de compañero de trabajo a la vez."
        }
        "Unzip the archive, then import the folder." => {
            "Descomprime el archivo ZIP e importa la carpeta."
        }
        "Import a companion" => "Importar un compañero de trabajo",
        "Contains pet.json and its spritesheet." => "Contiene pet.json y su hoja de sprites.",
        "Put pet.json at the root or inside one folder in the ZIP." => {
            "Pon pet.json en la raíz o dentro de una sola carpeta del ZIP."
        }
        "Export…" => "Exportar…",
        "Export companion…" => "Exportar compañero de trabajo…",
        "Import companion…" => "Importar compañero de trabajo…",
        "Download {collection}" => "Descargar {collection}",
        "Downloading {collection}…" => "Descargando {collection}…",
        "The {collection} collection was added: {count} companions." => {
            "Se agregó la colección {collection}: {count} compañeros de trabajo."
        }
        "{installed} of {total} {collection} companions were installed. {error}" => {
            "Se instalaron {installed} de {total} compañeros de trabajo de {collection}. {error}"
        }
        "Choose a name ending in .zip." => "Elige un nombre que termine en .zip.",
        "Companion exported as .zip." => "Se exportó el compañero de trabajo como .zip.",
        "Could not export the companion" => "No se pudo exportar el compañero de trabajo",
        "Delete companion…" => "Eliminar compañero de trabajo…",
        "Delete companion" => "Eliminar compañero de trabajo",
        "Delete companion «{name}»? This removes it from Osdy Code." => {
            "¿Eliminar el compañero de trabajo «{name}»? Se quita de Osdy Code."
        }
        "Lives in {path}; Osdy Code doesn't change it." => {
            "Vive en {path}; Osdy Code no lo modifica."
        }
        "This companion changed since you confirmed; nothing was deleted." => {
            "Este compañero de trabajo cambió desde que confirmaste; no se eliminó nada."
        }
        "Could not delete the companion" => "No se pudo eliminar el compañero de trabajo",
        "The companion is not in the app's pet store." => {
            "El compañero de trabajo no está en la biblioteca de la app."
        }
        "The app's pet store overlaps the read-only Codex store." => {
            "La biblioteca de la app coincide con la biblioteca de solo lectura de Codex."
        }
        "Sources: Imported, Included, and Codex" => "Fuentes: importados, incluidos y Codex",
        "Show companion" => "Mostrar compañero de trabajo",
        "Desktop placement is available on macOS and Windows." => {
            "El escritorio está disponible en macOS y Windows."
        }
        "Reduced motion is on: the companion holds its resting pose." => {
            "Movimiento reducido activo: el compañero de trabajo muestra la pose de reposo."
        }
        "Reduced motion follows the app setting." => {
            "El movimiento reducido sigue el ajuste de la app."
        }
        "Create with Codex" => "Crear con Codex",
        "The new companion will be saved, selected and turned on." => {
            "El nuevo compañero de trabajo se guardará, quedará seleccionado y se activará."
        }
        "Creating a companion" => "Creando un compañero de trabajo",
        "Preparing" => "Preparando",
        "Imagining the look" => "Imaginando su aspecto",
        "Drawing poses" => "Dibujando sus poses",
        "Saving the companion" => "Guardando el compañero de trabajo",
        "Companion ready" => "Compañero de trabajo listo",
        "Could not create the companion" => "No se pudo crear el compañero de trabajo",
        "No companion was added." => "No se agregó ningún compañero de trabajo.",
        "Cancel creation" => "Cancelar creación",
        "Cancel companion creation?" => "¿Cancelar la creación del compañero de trabajo?",
        "Keep creating" => "Seguir creando",
        "Codex will stop. You can edit the description and try again." => {
            "Se detendrá Codex. Puedes editar la descripción y volver a intentar."
        }
        "In the window" => "En la ventana",
        "On the desktop" => "En el escritorio",
        "Small" => "Pequeña",
        "Medium" => "Mediana",
        "Large" => "Grande",
        "No companions found yet." => "Todavía no hay compañeros de trabajo.",
        "Could not import the companion" => "No se pudo importar el compañero de trabajo",
        "Look again" => "Buscar de nuevo",
        "Create companion" => "Crear compañero de trabajo",
        "Companion description (required)" => "Descripción del compañero de trabajo (obligatoria)",
        "Companion name (optional)" => "Nombre del compañero de trabajo (opcional)",
        "Reference image…" => "Imagen de referencia…",
        "Remove reference image" => "Quitar imagen de referencia",
        "Uses the Codex CLI and the hatch-pet skill. It can take about 30 minutes and uses your Codex plan. Your description and any reference image are sent to Codex." => {
            "Usa la CLI de Codex y la habilidad hatch-pet. Puede tardar unos 30 minutos y consume parte de tu plan de Codex. La descripción y la imagen de referencia, si agregas una, se envían a Codex."
        }
        "Preparing tools…" => "Preparando herramientas…",
        "Starting Codex…" => "Iniciando Codex…",
        "Run folder" => "Carpeta de generación",
        "Codex is creating your companion…" => "Codex está creando tu compañero de trabajo…",
        "Cancelling companion creation…" => "Cancelando la creación del compañero de trabajo…",
        "Importing the generated companion…" => "Importando el compañero de trabajo generado…",
        "{companion} was added and selected." => "Se agregó y seleccionó a {companion}.",
        "Companion creation cancelled." => "Se canceló la creación del compañero de trabajo.",
        "Enter a companion description." => "Escribe una descripción del compañero de trabajo.",
        "Use at most {max} characters for the companion description." => {
            "Usa hasta {max} caracteres para la descripción del compañero de trabajo."
        }
        "Use at most {max} characters for the companion name." => {
            "Usa hasta {max} caracteres para el nombre del compañero de trabajo."
        }
        "Choose a PNG, JPG or WebP reference image." => {
            "Elige una imagen de referencia PNG, JPG o WebP."
        }
        "Could not open the reference image picker" => {
            "No se pudo abrir el selector de imágenes de referencia"
        }
        "no app data folder" => "No se encontró la carpeta de datos de la aplicación",
        "Could not cancel companion creation" => {
            "No se pudo cancelar la creación del compañero de trabajo"
        }
        "Codex CLI not found" => "No se encontró la CLI de Codex",
        "Could not create the companion run folder" => {
            "No se pudo crear la carpeta de generación del compañero de trabajo"
        }
        "Could not copy the reference image" => "No se pudo copiar la imagen de referencia",
        "The reference image must be a regular file" => {
            "La imagen de referencia debe ser un archivo normal"
        }
        "Could not start companion creation" => {
            "No se pudo iniciar la creación del compañero de trabajo"
        }
        "Could not finish companion creation" => {
            "No se pudo terminar la creación del compañero de trabajo"
        }
        "Could not finish reading Codex output" => "No se pudo terminar de leer la salida de Codex",
        "Codex could not create the companion" => "Codex no pudo crear el compañero de trabajo",
        "Could not start the Codex CLI" => "No se pudo iniciar la CLI de Codex",
        "Could not import the generated companion" => {
            "No se pudo importar el compañero de trabajo generado"
        }
        "Codex finished without creating the companion" => {
            "Codex terminó sin crear el compañero de trabajo"
        }
        "Could not save the Codex run logs" => "No se pudieron guardar los registros de Codex",
        "Could not prepare the companion's Python tools" => {
            "No se pudieron preparar las herramientas de Python del compañero de trabajo"
        }
        "Check that uv or Python 3 can install Pillow, then try again." => {
            "Comprueba que uv o Python 3 puedan instalar Pillow y vuelve a intentarlo."
        }
        "Install uv or Python 3 with venv support, then try again." => {
            "Instala uv o Python 3 con soporte para venv y vuelve a intentarlo."
        }
        "A pixel figure gets up and stretches. The clock starts when the app opens; changing how often keeps counting from then." => {
            "Una figura pixelada se levanta y se estira. El reloj empieza al abrir la aplicación; si cambias el intervalo, se sigue contando desde ese momento."
        }
        "Reminder" => "Recordatorio",
        "Off" => "Desactivado",
        "On" => "Activado",
        "Every" => "Cada",
        "Show it now" => "Mostrar ahora",
        "1 hour" => "1 hora",
        "2 hours" => "2 horas",
        "Drops fall over the window and fill a glass. The clock starts when the app opens; changing how often keeps counting from then." => {
            "Caen gotas por la ventana y llenan un vaso. El tiempo se cuenta desde que abres la app, aunque cambies la frecuencia."
        }
        "No recordings yet." => "Todavía no hay grabaciones.",
        "Stop and show file" => "Detener y mostrar el archivo",
        "Start recording" => "Iniciar grabación",
        "Diagnostics" => "Diagnóstico",
        "Show last recording" => "Mostrar la última grabación",
        "Recording to {name}" => "Grabando en {name}",
        "Last recording: {file}" => "Última grabación: {file}",
        "If the app uses too much CPU or memory, start a recording, do what makes it happen for a few minutes, then stop. It saves only numbers and program names (never prompts, conversations or paths) and nothing leaves this computer: attach the file to your issue on GitHub." => {
            "Si la app usa demasiada CPU o memoria, inicia una grabación, reproduce el problema durante unos minutos y detén la grabación. Solo se guardan cifras y nombres de programas (nunca instrucciones, conversaciones ni rutas). Nada sale de este equipo: adjunta el archivo a tu incidencia en GitHub."
        }
        "This computer" => "Este equipo",
        "Command" => "Comando",
        "Where agents run" => "Dónde se ejecutan los agentes",
        "Agents run on" => "Ejecutar agentes en",
        "Distro" => "Distribución",
        "Looking for WSL distros…" => "Buscando distribuciones de WSL…",
        "No WSL distros found. Install one with wsl --install." => {
            "No se encontraron distribuciones de WSL. Instala una con wsl --install."
        }
        "default · gentle-shell found" => "predeterminada · gentle-shell disponible",
        "gentle-shell found" => "gentle-shell disponible",
        "default · no gentle-shell" => "predeterminada · sin gentle-shell",
        "no gentle-shell" => "sin gentle-shell",
        "A command that runs a program in that environment, as argv (OrbStack: orb -m dev --, Lima: limactl shell dev, a container: docker exec -i dev). Press Enter to use it." => {
            "Un comando que ejecuta un programa en ese entorno, como argv (OrbStack: orb -m dev --, Lima: limactl shell dev, un contenedor: docker exec -i dev). Pulsa Enter para usarlo."
        }
        "Agents, terminals, git and Setup run here; open agent tabs stay where they started. A project opened from \\\\wsl.localhost\\<distro>\\ always runs in that distro." => {
            "Los agentes, las terminales, git y la configuración inicial se ejecutan aquí. Las pestañas de agentes abiertas mantienen su entorno. Un proyecto abierto desde \\\\wsl.localhost\\<distro>\\ siempre se ejecuta en esa distribución."
        }
        "Checking {label}…" => "Comprobando {label}…",
        "New agent tabs run on {label}." => {
            "Las nuevas pestañas de agentes se ejecutan en {label}."
        }
        "gentle-shell wasn't found on {label}. Install it there first." => {
            "No se encontró gentle-shell en {label}. Instálalo allí primero."
        }
        "Terminal font now follows the code font. Click to undo." => {
            "La terminal ahora usa la fuente de código. Haz clic para deshacer."
        }
        "Search fonts…" => "Buscar fuentes…",
        "Interface font" => "Fuente de la interfaz",
        "Code font" => "Fuente de código",
        "Terminal font" => "Fuente de la terminal",
        "Same as code font" => "Igual que la fuente de código",
        "Default" => "Predeterminada",
        "No installed font matches." => "No se encontró ninguna fuente instalada que coincida.",
        "{slot} changed to {family}. Click to undo." => {
            "{slot}: se cambió a {family}. Haz clic para deshacer."
        }
        "{slot} reset to default. Click to undo." => {
            "{slot}: se restauró la fuente predeterminada. Haz clic para deshacer."
        }
        "{slot} size changed to {size} px. Click to undo." => {
            "{slot}: el tamaño cambió a {size} px. Haz clic para deshacer."
        }
        "Paste a theme link (https://…/name.gentletheme)" => {
            "Pega un enlace a un tema (https://…/name.gentletheme)"
        }
        "Import theme" => "Importar tema",
        "A theme link starts with https://" => "El enlace a un tema empieza con https://",
        "Animated backgrounds" => "Fondos animados",
        "Your Pi themes" => "Tus temas de Pi",
        "Popular" => "Populares",
        "This theme has no background picture to blur." => {
            "Este tema no tiene una imagen de fondo que desenfocar."
        }
        "Softens the theme's animated scene (scenes are faded, not blurred)." => {
            "Atenúa la escena animada del tema (las escenas se atenúan, no se desenfocan)."
        }
        "Blurs the theme's picture; its animated scene is faded, not blurred." => {
            "Desenfoca la imagen del tema. La escena animada se atenúa, pero no se desenfoca."
        }
        "Blurs the theme's background picture." => "Desenfoca la imagen de fondo del tema.",
        "Theme" => "Tema",
        "Window & interface" => "Ventana e interfaz",
        "Transparency" => "Transparencia",
        "How much the desktop or the theme's background shows through the window. Past 80%, text trades readability for glass." => {
            "Cuánto se ve el escritorio o el fondo del tema a través de la ventana. Pasado el 80 %, el texto cede legibilidad a cambio de transparencia."
        }
        "Blur" => "Desenfoque",
        "Opacity" => "Opacidad",
        "How solid the areas with text are. Up to 80% transparency, text always stays readable (WCAG AA)." => {
            "Qué tan opacas son las zonas con texto. Hasta el 80 % de transparencia, el texto siempre se puede leer (WCAG AA)."
        }
        "Panel color" => "Color de paneles",
        "How much of the theme's color tells the panels apart. At 0% they all share one tint." => {
            "Cuánto color del tema distingue los paneles. Con 0 %, todos comparten el mismo tono."
        }
        // SQL colors.
        "SQL colors" => "Colores del SQL",
        "Reset all" => "Restablecer todo",
        "Like the theme" => "Como el tema",
        "High contrast" => "Alto contraste",
        "Custom" => "Personalizado",
        "Keywords" => "Palabras clave",
        "Texts" => "Textos",
        "Numbers" => "Números",
        "Comments" => "Comentarios",
        "Names" => "Nombres",
        "Operators" => "Operadores",
        "Each set has colors for dark themes and for light ones." => {
            "Cada juego trae colores para temas oscuros y para temas claros."
        }
        "These changes are for dark themes. Light ones keep their own." => {
            "Estos cambios son para los temas oscuros. Los claros guardan los suyos."
        }
        "These changes are for light themes. Dark ones keep their own." => {
            "Estos cambios son para los temas claros. Los oscuros guardan los suyos."
        }
        "Hard to read on this background: {ratio} to 1" => {
            "Se lee mal sobre este fondo: {ratio} a 1"
        }
        "Type 6 digits, like #7aa2f7" => "Escribe 6 cifras, como #7aa2f7",
        "Color of {part}: {color}" => "Color de {part}: {color}",
        "{color}, medium" => "{color} medio",
        "{color}, soft" => "{color} suave",
        "Sky blue" => "Celeste",
        "Magenta" => "Magenta",
        "Gray" => "Gris",
        "Medium gray" => "Gris medio",
        "Faint gray" => "Gris tenue",
        "Text color" => "Color del texto",
        "'January'" => "'Enero'",
        "-- note" => "-- nota",
        "dbo.Customers" => "dbo.Clientes",
        "SELECT SUM(5)\n'January' -- note" => "SELECT SUM(5)\n'Enero' -- nota",
        "-- Balance per customer in January\nSELECT c.Name, COUNT(f.Id) AS Invoices,\n       SUM(f.Balance + f.LateFee) AS Total\nFROM dbo.Invoices AS f\nJOIN dbo.Customers AS c ON c.Id = f.CustomerId\nWHERE f.Month = 'January' AND f.Balance > 1250\nGROUP BY c.Name\nORDER BY Total DESC;" => {
            "-- Saldo por cliente en enero\nSELECT c.Nombre, COUNT(f.Id) AS Facturas,\n       SUM(f.Saldo + f.Mora) AS Total\nFROM dbo.Facturas AS f\nJOIN dbo.Clientes AS c ON c.Id = f.ClienteId\nWHERE f.Mes = 'Enero' AND f.Saldo > 1250\nGROUP BY c.Nombre\nORDER BY Total DESC;"
        }
        "Fonts" => "Fuentes",
        "Scene motion" => "Movimiento de las escenas",
        "Typing paws & notes" => "Huellas y notas al escribir",
        "Typing effects" => "Efectos al escribir",
        "Shake" => "Temblor",
        "Glow" => "Destello",
        "Combo" => "Combo",
        "Sparks" => "Chispas",
        "Ripple" => "Onda",
        "Pop" => "Rebote",
        "Select any combination. Effects pause when Reduce Motion is on." => {
            "Elegí cualquier combinación. Los efectos se pausan si Reducir movimiento está activado."
        }
        "Gently moves the input on each keystroke." => {
            "Mueve suavemente el campo con cada pulsación."
        }
        "Lights up the edge of the input as you type." => "Ilumina el borde del campo al escribir.",
        "Counts consecutive keystrokes until you pause." => {
            "Cuenta las pulsaciones seguidas hasta que hacés una pausa."
        }
        "Scatters tiny sparks from the caret." => "Dispersa pequeñas chispas desde el cursor.",
        "Sends a ring out from the caret." => "Expande un anillo desde el cursor.",
        "Makes the letter you just typed grow and fade." => {
            "Agranda la letra que acabás de escribir y la desvanece."
        }
        "Type here to try your effects…" => "Escribí acá para probar tus efectos…",
        "Preview animations are paused while Reduce Motion is on." => {
            "Las animaciones de la vista previa están en pausa porque Reducir movimiento está activado."
        }
        "Nothing you type here is sent or saved." => {
            "Nada de lo que escribas acá se envía ni se guarda."
        }
        "OLED Black stays solid black at any transparency, so an OLED screen keeps those pixels off." => {
            "OLED Black se mantiene en negro puro con cualquier transparencia, para que las pantallas OLED mantengan esos píxeles apagados."
        }
        "Theme library" => "Biblioteca de temas",
        "Downloading…" => "Descargando…",
        "Import…" => "Importar…",
        "Open the themes folder" => "Abrir la carpeta de temas",
        "Interface size" => "Tamaño de la interfaz",
        "Smaller" => "Reducir",
        "Bigger" => "Ampliar",
        "Reset" => "Restablecer",
        "Share: save it as one file" => "Compartir: guardar en un solo archivo",
        "Delete theme" => "Eliminar tema",
        "Delete theme?" => "¿Eliminar el tema?",
        "This permanently deletes “{name}”. Separate scene and image files are kept." => {
            "Vas a eliminar «{name}» de forma permanente. Los archivos de escena e imagen que estén aparte se conservan."
        }
        "Deleted “{name}”." => "Se eliminó «{name}».",
        "Couldn't delete the theme: {error}" => "No se pudo eliminar el tema: {error}",
        "Added “{name}” and switched to it." => "Se agregó y activó «{name}».",
        "Couldn't read" => "No se pudo leer",
        "Couldn't download the theme: {error}" => "No se pudo descargar el tema: {error}",
        "Couldn't share it: {error}" => "No se pudo compartir: {error}",
        "Couldn't save it: {error}" => "No se pudo guardar: {error}",
        "This theme's scene stopped: {error}" => "La escena de este tema se detuvo: {error}",
        "Couldn't download the theme: HTTP {status}" => {
            "No se pudo descargar el tema: HTTP {status}"
        }
        "Saved {path}: send it to anyone with the app, they import it here." => {
            "Se guardó {path}. Envíalo a quien use la app para que lo importe aquí."
        }
        "{bigger} bigger · {smaller} smaller · {reset} resets" => {
            "{bigger} amplía · {smaller} reduce · {reset} restablece"
        }
        "Scenes only move while this window is in front.\nOn battery, they move at Calm at most.\nWhile saving power, they hold still." => {
            "Las escenas solo se mueven con la ventana al frente.\nCon batería, como máximo usan el modo Suave.\nEn modo de ahorro de energía, se quedan quietas."
        }
        "Ask an agent for one (“a theme with koi in a pond, in my colors”): it writes the theme and its scene to the app's themes folder and it shows up here. Share any of them with the share button on its card; import one you got with a link, Import…, or by dropping its file here." => {
            "Pídele un tema a un agente («un tema con carpas koi en un estanque, en mis colores»): guardará el tema y su escena en la carpeta de temas de la app y aparecerá aquí. Comparte un tema desde su tarjeta. Para importar uno, usa un enlace, selecciona Importar… o arrastra el archivo aquí."
        }
        "Smooth" => "Fluido",
        "Calm" => "Suave",
        "Still" => "Fijo",
        "Full motion, up to 24 fps." => "Movimiento completo, hasta 24 fps.",
        "Half the rate. Easier on battery." => "A la mitad de velocidad. Consume menos batería.",
        "No motion. Costs nothing." => "Sin movimiento ni consumo adicional.",
        "Saving power: scenes hold still." => "Ahorro de energía: las escenas no se mueven.",
        "On battery: scenes move at Calm." => "Con batería: las escenas se mueven en modo Suave.",
        "Auto" => "Automático",
        "Paws and notes float up as you type, unless the system reduces motion." => {
            "Las huellas y las notas flotan al escribir, salvo si el sistema reduce el movimiento."
        }
        "No paws or notes while typing." => "Sin huellas ni notas al escribir.",
        "GitHub releases" => "Publicaciones en GitHub",
        "Development build: automatic update checks are off." => {
            "Versión de desarrollo: la búsqueda automática de actualizaciones está desactivada."
        }
        "Checking GitHub for a newer release…" => "Buscando una versión más reciente en GitHub…",
        "You're on the latest release." => "Tienes la versión más reciente.",
        "Downloads the release for this computer, checks it against the published SHA-256 and replaces the app. The running app keeps working until you restart." => {
            "Descarga la versión para este equipo, verifica el SHA-256 publicado y reemplaza la app. La app sigue funcionando hasta que la reinicies."
        }
        "Try again" => "Reintentar",
        "Download & install" => "Descargar e instalar",
        "Release notes" => "Notas de la versión",
        "Skip this version" => "Omitir esta versión",
        "Restart to use it. Workspaces are saved first and reopen as you left them." => {
            "Reinicia para usarla. Los espacios de trabajo se guardan y se vuelven a abrir tal como los dejaste."
        }
        "Restart now" => "Reiniciar ahora",
        "App" => "Aplicación",
        "Skipping {version}. Check for updates to see it again." => {
            "Omitiste la versión {version}. Busca actualizaciones para volver a verla."
        }
        "{version} (development build)" => "{version} (versión de desarrollo)",
        "Osdy Code Desktop {version} is available" => "Osdy Code Desktop {version} está disponible",
        "Update available" => "Actualización disponible",
        "Osdy Code Desktop {version} is available. Download and install it now?" => {
            "Osdy Code Desktop {version} está disponible. ¿Quieres descargarla e instalarla ahora?"
        }
        "Not now" => "Ahora no",
        "you have {version}" => "tienes la versión {version}",
        "Downloading Osdy Code Desktop {version}…" => "Descargando Osdy Code Desktop {version}…",
        "Verified. Installing Osdy Code Desktop {version}…" => {
            "Verificación completa. Instalando Osdy Code Desktop {version}…"
        }
        "Osdy Code Desktop {version} is installed" => "Osdy Code Desktop {version} está instalado",
        "{done} of {total}" => "{done} de {total}",
        "Updating…" => "Actualizando…",
        "Runs gentle-shell upgrade. Open agent tabs then restart on the new version and keep their conversations; a tab mid-turn switches when the turn ends." => {
            "Ejecuta gentle-shell upgrade. Las pestañas de agentes abiertas se reinician con la nueva versión y conservan sus conversaciones. Si hay un turno en curso, esperan a que termine."
        }
        "Runs gentle-shell upgrade --channel main. Open agent tabs then restart on the new build and keep their conversations; a tab mid-turn switches when the turn ends." => {
            "Ejecuta gentle-shell upgrade --channel main. Las pestañas de agentes abiertas se reinician con la nueva compilación y conservan sus conversaciones. Si hay un turno en curso, esperan a que termine."
        }
        "The Pi update didn't finish." => "La actualización de Pi no se completó.",
        "The Pi update finished." => "La actualización de Pi se completó.",
        "Updating Pi…" => "Actualizando Pi…",
        "Update Pi" => "Actualizar Pi",
        "This can take several minutes." => "Esto puede tardar varios minutos.",
        "Updates Engram the way it was installed (Homebrew, or the release the app downloaded). Your memories stay." => {
            "Actualiza Engram con el mismo método de instalación (Homebrew o la versión que descargó la app). Tus recuerdos se conservan."
        }
        "Update now" => "Actualizar ahora",
        "This can take several minutes. Open agent tabs restart when it ends." => {
            "Esto puede tardar varios minutos. Las pestañas de agentes abiertas se reinician al terminar."
        }
        "Open agent tabs restarted on it and kept their conversations. Nothing else to do." => {
            "Las pestañas de agentes abiertas se reiniciaron con esta versión y conservaron sus conversaciones. No necesitas hacer nada más."
        }
        "Open agent tabs restarted on it. Gentle Shell's output below says what is left to do." => {
            "Las pestañas de agentes abiertas se reiniciaron con esta versión. La salida de Gentle Shell indica qué falta por hacer."
        }
        "The update didn't finish" => "La actualización no se completó",
        "Gentle Shell's output is below; the version you had keeps running." => {
            "La salida de Gentle Shell aparece abajo. Tu versión anterior sigue en uso."
        }
        "Could not remember the skip: {error}" => "No se pudo guardar la versión omitida: {error}",
        "Gentle Shell main has a newer commit {commit}" => {
            "Gentle Shell main tiene un commit más reciente: {commit}"
        }
        "Gentle Shell {version} is installed" => "Gentle Shell {version} está instalado",
        "Gentle Shell {version} is installed, but the update didn't finish" => {
            "Gentle Shell {version} está instalado, pero la actualización no se completó"
        }
        "Engram {version} is installed. An Engram server that's already running keeps the old version until it restarts." => {
            "Engram {version} está instalado. Si un servidor de Engram ya está en ejecución, seguirá usando la versión anterior hasta que se reinicie."
        }
        "{launcher} comes first. Remove the old package with `npm uninstall -g gentle-pi`, then open Configuration again." => {
            "{launcher} tiene prioridad. Elimina el paquete anterior con `npm uninstall -g gentle-pi` y vuelve a abrir Configuración."
        }
        "{tool} {version} is available" => "{tool} {version} está disponible",
        "Gentle Shell {version} installed, but the app still runs {running}" => {
            "Gentle Shell {version} está instalado, pero la app sigue ejecutando {running}"
        }
        "not overridden" => "sin sustitución",
        "override in use" => "sustitución en uso",
        "override declared but unusable" => "sustitución declarada, pero no disponible",
        "present" => "presente",
        "missing" => "ausente",
        "valid" => "válido",
        "invalid" => "no válido",
        "not saved" => "sin guardar",
        "Persona" => "Persona",
        "Dev binary" => "Ejecutable de desarrollo",
        "Delegation assets" => "Recursos de delegación",
        "Review assets" => "Recursos de revisión",
        "up to date" => "al día",
        "override in use (sha256 {prefix}…)" => "sustitución en uso (sha256 {prefix}…)",
        "models.json {config} · routing {routing}" => {
            "models.json {config} · enrutamiento {routing}"
        }
        "{count} stale (/gentle:install-{owner} --force)" => {
            "{count} sin actualizar (/gentle:install-{owner} --force)"
        }
        "{count} replaced by you" => "{count} con cambios tuyos",
        "{count} shadowed by your agents" => "{count} sustituidos por tus agentes",
        "off" => "desactivado",
        "on" => "activado",
        "{color} · {rose} · text {text}" => "{color} · {rose} · texto {text}",
        "rose on" => "rosa activada",
        "rose off" => "rosa desactivada",
        "not found in {label} (only Windows' {path})" => {
            "No se encontró en {label} (solo se encontró {path} de Windows)"
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use crate::i18n::{Language, tr};

    #[test]
    fn settings_a_translates_navigation_controls_and_status_templates() {
        for (english, spanish) in [
            ("Environment and setup", "Entorno y configuración"),
            ("Category: {category}", "Categoría: {category}"),
            ("Where agents run", "Dónde se ejecutan los agentes"),
            ("Where", "Dónde"),
            ("In the window", "En la ventana"),
            ("On the desktop", "En el escritorio"),
            ("Check for updates", "Buscar actualizaciones"),
            (
                "Gentle Shell {version} is installed",
                "Gentle Shell {version} está instalado",
            ),
            ("Search fonts…", "Buscar fuentes…"),
        ] {
            assert_eq!(tr(Language::Spanish, english), spanish, "{english}");
            assert_eq!(tr(Language::English, english), english);
        }
    }
}

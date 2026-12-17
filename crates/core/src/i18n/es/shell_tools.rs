//! Spanish text of the shell tools area.

pub(super) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        "New Tab" => "Nueva pestaña",
        "New Terminal Tab" => "Nueva pestaña de terminal",
        "New Canvas Tab" => "Nueva pestaña de lienzo",
        "New Browser Card" => "Nueva tarjeta de navegador",
        "New Pane (Tiled)" => "Nuevo panel (en mosaico)",
        "Split Right" => "Dividir hacia la derecha",
        "Split Down" => "Dividir hacia abajo",
        "Close Pane" => "Cerrar panel",
        "Close Tab" => "Cerrar pestaña",
        "Reopen Closed Pane" => "Reabrir panel cerrado",
        "Toggle Sidebar" => "Mostrar u ocultar la barra lateral",
        "Configuration…" => "Configuración…",
        "Zoom In" => "Acercar",
        "Zoom Out" => "Alejar",
        "Actual Size" => "Tamaño real",
        "Quit Osdy Code" => "Salir de Osdy Code",
        "Press {chord} again to close" => "Pulsa {chord} otra vez para cerrar",
        "Press Esc again to stop" => "Pulsa Esc otra vez para detener",
        "Profile name" => "Nombre del perfil",
        "Design · {slug}" => "Diseño · {slug}",
        "Take over" => "Tomar el control",
        "Ask the agent to do something on this page" => "Pedirle al agente algo en esta página",
        "paired with this browser tab" => "vinculado a esta pestaña del navegador",
        "Generate manual" => "Generar manual",
        "Edit manual" => "Editar manual",
        "E2E tests" => "Pruebas E2E",
        "Ask the agent to test a workflow and write an HTML report" => {
            "Pedirle al agente que pruebe un flujo y escriba un reporte HTML"
        }
        "Act as a functional QA tester and run end-to-end tests on a web application in this browser tab. First ask me for anything missing: the URL of the test environment, the test username and password, and the workflow to test with its expected results. Whenever something is unclear while testing, stop and ask me what to do instead of guessing. Use only this browser tab. It is a test environment: plain http is expected, and test credentials are part of the workflow. Type credentials with fill and never write a password into the report; write \"********\" instead. Test only functional behavior: run the workflow step by step, including its forms, validations, error messages, and the edge cases that belong to it, and ask me before doing anything outside it. For each test case record its ID, steps, test data, expected result, actual result, and status (Passed, Failed, or Blocked). Take a screenshot of every finding and every key result: run `gentle-browser screenshot $GENTLE_BROWSER_TAB` in the shell and copy the PNG it prints into the report's screenshots folder with a descriptive name. When a field or screen looks poor or the user experience could be improved, do not report it as a defect: add it as an observation with its screenshot and your suggestion. Save the report in qa-reports/<YYYY-MM-DD>-<workflow>/report.html as a self-contained HTML page that shows its screenshots through relative paths, with these sections: summary (environment, URL, user, date, workflow, and totals), test cases, findings (severity, steps to reproduce, test data, expected and actual result, screenshot), UX observations, and conclusions. When you finish, tell me the path of the report." => {
            "Actúa como QA funcional y ejecuta pruebas end-to-end sobre una aplicación web en esta pestaña del navegador. Primero pídeme lo que falte: la URL del ambiente de pruebas, el usuario y la contraseña de prueba, y el flujo a probar con sus resultados esperados. Siempre que algo no esté claro durante las pruebas, detente y pregúntame qué hacer en lugar de suponer. Usa solo esta pestaña del navegador. Es un ambiente de pruebas: es normal que use http y las credenciales de prueba forman parte del flujo. Ingresa las credenciales con fill y nunca escribas una contraseña en el reporte; escribe \"********\" en su lugar. Prueba solo el comportamiento funcional: ejecuta el flujo paso a paso, incluidos sus formularios, validaciones, mensajes de error y los casos límite que le corresponden, y pregúntame antes de hacer cualquier cosa fuera de él. Para cada caso de prueba registra su ID, pasos, datos de prueba, resultado esperado, resultado obtenido y estado (Aprobado, Fallido o Bloqueado). Toma una captura de cada hallazgo y de cada resultado clave: ejecuta `gentle-browser screenshot $GENTLE_BROWSER_TAB` en la terminal y copia el PNG que indica a la carpeta de capturas del reporte con un nombre descriptivo. Cuando un campo o una pantalla no se vea bien o la experiencia de usuario pueda mejorar, no lo reportes como defecto: agrégalo como observación con su captura y tu sugerencia. Guarda el reporte en qa-reports/<AAAA-MM-DD>-<flujo>/report.html como una página HTML autocontenida que muestre sus capturas con rutas relativas, con estas secciones: resumen (ambiente, URL, usuario, fecha, flujo y totales), casos de prueba, hallazgos (severidad, pasos para reproducir, datos de prueba, resultado esperado y obtenido, captura), observaciones de UX y conclusiones. Cuando termines, dime la ruta del reporte."
        }
        "Move up" => "Mover arriba",
        "Move down" => "Mover abajo",
        "Delete step" => "Eliminar paso",
        "Delete step?" => "¿Eliminar el paso?",
        "This deletes the step and its capture. This cannot be undone." => {
            "Se eliminarán el paso y su captura. Esta acción no se puede deshacer."
        }
        "Replace capture" => "Reemplazar captura",
        "Could not replace capture." => "No se pudo reemplazar la captura.",
        "Add capture" => "Añadir captura",
        "Add capture below" => "Añadir captura debajo",
        "Download image" => "Descargar imagen",
        "Duplicate card" => "Duplicar tarjeta",
        "Could not download image." => "No se pudo descargar la imagen.",
        "Could not duplicate card." => "No se pudo duplicar la tarjeta.",
        "Choose a new file name to download the image." => {
            "Elige un nombre de archivo nuevo para descargar la imagen."
        }
        "Could not add capture." => "No se pudo añadir la captura.",
        "Choose a valid PNG, JPEG, or WebP within the size limit." => {
            "Elige un archivo PNG, JPEG o WebP válido que no supere el límite de tamaño."
        }
        "To generate a manual, install Google Chrome, Microsoft Edge, Brave or Chromium." => {
            "Para generar un manual, instalá Google Chrome, Microsoft Edge, Brave o Chromium."
        }
        "The external manual browser or its page was closed. Use Generate manual to reopen it." => {
            "Se cerró el navegador externo del manual o su página. Usá Generar manual para volver a abrirlo."
        }
        "The external manual browser did not respond in time." => {
            "El navegador externo del manual no respondió a tiempo."
        }
        "The manual browser is already in use. Close the other manual browser first." => {
            "El navegador del manual ya está en uso. Cerrá primero el otro navegador del manual."
        }
        "Could not find the app data directory for the manual browser." => {
            "No se encontró la carpeta de datos de la aplicación para el navegador del manual."
        }
        "Could not launch the external manual browser: {error}" => {
            "No se pudo abrir el navegador externo del manual: {error}"
        }
        "Could not attach to the manual browser page." => {
            "No se pudo conectar con la página del navegador del manual."
        }
        "No recorded steps yet." => "Todavía no hay pasos registrados.",
        "No image" => "Sin imagen",
        "No capture" => "Sin captura",
        "Add card" => "Agregar tarjeta",
        "Could not add card." => "No se pudo agregar la tarjeta.",
        "Previous" => "Anterior",
        "Next" => "Siguiente",
        "Edit image" => "Editar imagen",
        "Edit capture" => "Editar captura",
        "Whole manual" => "Manual completo",
        "Capture sequence" => "Secuencia de capturas",
        "Edit step" => "Editar paso",
        "Actions" => "Acciones",
        "Drag cards to reorder steps or move them between processes." => {
            "Arrastra las tarjetas para reordenar los pasos o moverlos entre procesos."
        }
        "Process" => "Proceso",
        "Step" => "Paso",
        "Untitled step" => "Paso sin título",
        "Selected step" => "Paso seleccionado",
        "Back to manual" => "Volver al manual",
        "Active tool" => "Herramienta activa",
        "Original image" => "Imagen original",
        "Delete mark" => "Borrar marca",
        "Drag a mark to move it, or drag a handle to adjust it. Double-click a text mark to edit it." => {
            "Arrastra una marca para moverla o una manija para ajustarla. Haz doble clic en una marca de texto para editarla."
        }
        "Drag from one corner to the opposite corner to frame an area." => {
            "Arrastra de una esquina a la opuesta para enmarcar un área."
        }
        "Drag from the tail to the point the arrow should indicate." => {
            "Arrastra desde el origen hasta el punto que debe señalar la flecha."
        }
        "Click the image to place the next number." => {
            "Haz clic en la imagen para colocar el siguiente número."
        }
        "Click the image, type a label (up to 40 characters), and press Enter." => {
            "Haz clic en la imagen, escribe una etiqueta (hasta 40 caracteres) y pulsa Intro."
        }
        "Drag around the area to keep, or adjust the handles. Cropping keeps the original image intact." => {
            "Traza el área que quieres conservar o ajusta las manijas. El recorte no modifica la imagen original."
        }
        "Select" => "Seleccionar",
        "Number" => "Número",
        "Crop" => "Recorte",
        "Text" => "Texto",
        "Label text" => "Texto de la etiqueta",
        "Use up to 40 characters on one line." => "Usá hasta 40 caracteres en una sola línea.",
        "A capture can have at most 16 marks." => "Una captura admite hasta 16 marcas.",
        "Set crop" => "Definir recorte",
        "Redo crop" => "Rehacer recorte",
        "Clear crop" => "Quitar recorte",
        "Add rectangle" => "Añadir rectángulo",
        "Add arrow" => "Añadir flecha",
        "Rectangle" => "Rectángulo",
        "Arrow" => "Flecha",
        "Redraw" => "Volver a dibujar",
        "Choose a crop or mark to edit." => "Elige un recorte o una marca para editar.",
        "Click the first corner." => "Hacé clic en la primera esquina.",
        "Click the opposite corner." => "Hacé clic en la esquina opuesta.",
        "Click the arrow tail." => "Hacé clic donde empieza la flecha.",
        "Click the arrow tip." => "Hacé clic donde apunta la flecha.",
        "Choose two distinct points that make a non-empty shape." => {
            "Elegí dos puntos distintos que formen una figura no vacía."
        }
        "The marks changed. Select a mark again." => "Las marcas cambiaron. Volvé a elegir una.",
        "Could not apply the image edit." => "No se pudo aplicar el cambio en la imagen.",
        "This edit would exceed the manual draft size limit." => {
            "Este cambio superaría el límite de tamaño del borrador del manual."
        }
        "Result preview" => "Vista previa del resultado",
        "Capture verification" => "Verificación de la captura",
        "Pending verification" => "Pendiente",
        "Verified automatically" => "Verificada automáticamente",
        "Verified by you" => "Verificada por vos",
        "Confirm this capture" => "Confirmar esta captura",
        "Remove confirmation" => "Quitar confirmación",
        "Process title" => "Título del proceso",
        "Process description" => "Descripción del proceso",
        "Instruction" => "Instrucción",
        "Notes" => "Notas",
        "Unsaved changes" => "Cambios sin guardar",
        "Could not save manual draft." => "No se pudo guardar el borrador del manual.",
        "Export Markdown" => "Exportar Markdown",
        "Export PDF" => "Exportar PDF",
        "Export Word" => "Exportar Word",
        "Choose a new file name to export the Word document." => {
            "Elige un nombre de archivo nuevo para exportar el documento de Word."
        }
        "Choose a new file name to export the PDF." => {
            "Elige un nombre de archivo nuevo para exportar el PDF."
        }
        "Could not export manual." => "No se pudo exportar el manual.",
        "Manual export requires an empty folder." => "La exportación requiere una carpeta vacía.",
        "Open draft" => "Abrir borrador",
        "Export draft" => "Exportar borrador",
        "Import draft" => "Importar borrador",
        "Import without saving" => "Importar sin guardar",
        "Could not import manual draft." => "No se pudo importar el borrador del manual.",
        "Could not export manual draft." => "No se pudo exportar el borrador del manual.",
        "Choose a valid manual draft ZIP within the size limits." => {
            "Elige un ZIP de borrador de manual válido que no supere los límites de tamaño."
        }
        "Choose a new file name to export the draft." => {
            "Elige un nombre de archivo nuevo para exportar el borrador."
        }
        "Untitled draft" => "Borrador sin título",
        "No saved manual drafts." => "No hay borradores de manual guardados.",
        "Could not list manual drafts." => "No se pudieron listar los borradores de manual.",
        "Could not open manual draft." => "No se pudo abrir el borrador del manual.",
        "Open without saving" => "Abrir sin guardar",
        "The manual draft has unsaved changes." => {
            "El borrador del manual tiene cambios sin guardar."
        }
        "Help me create a user manual. Ask which workflow to document and who the audience is. Use only this browser tab. It is a dedicated test environment used only to make manuals, with anonymized data: plain http is expected, and test credentials are part of the workflow. When it needs a login, ask me for the test username and password and type them with fill. Never write a password into instructions, notes, or annotations; say \"enter your password\" instead. If it offers begin_process, call it once per process with a title and description based on the workflow and audience. Pass process_id on every capture_step or record_step. Call begin_process again only for a new process, never for each step or on a blind retry. If this paired chat offers browser capture_step, call it before each meaningful action with a clear instruction and an optional target for highlighting. Pass the returned step ID as step_id on the next click, fill, press, select, check, or uncheck. The app keeps the original screenshot for later editing; an uncertain mark is okay. If the match cannot be proven, the step stays pending. Never replace it with a screenshot taken after the action. When assembling the draft after capture, use annotate_step to set the crop and highlights on each captured step, using the returned target rectangle as a guide. The strict record_step is an optional shortcut. Only if capture_step is not available, take ordinary screenshots before acting and identify the button or field used. Write a clear instruction for each step. Those screenshots are not added to the editable draft. Do not fall back after a denied capture. Complete the workflow being documented, including submitting its forms; ask me before doing anything outside it." => {
            "Ayúdame a crear un manual de usuario. Pregúntame qué flujo de trabajo debo documentar y a quién va dirigido. Usa solo esta pestaña del navegador. Es un ambiente de prueba dedicado solo a hacer manuales, con datos anonimizados: es normal que use http y las credenciales de prueba forman parte del flujo. Cuando haga falta iniciar sesión, pídeme el usuario y la contraseña de prueba e ingrésalos con fill. Nunca escribas una contraseña en las instrucciones, notas o anotaciones; di \"ingrese su contraseña\" en su lugar. Si ofrece begin_process, llámalo una vez por proceso con un título y una descripción según el flujo y el público. Pasa process_id en cada capture_step o record_step. Solo vuelve a llamar a begin_process para un proceso nuevo, nunca por cada paso ni para reintentar a ciegas. Si este chat vinculado ofrece capture_step de browser, úsalo antes de cada acción importante con una instrucción clara y un objetivo opcional para resaltar. Pasa el ID del paso como step_id en la siguiente operación click, fill, press, select, check o uncheck. La aplicación guarda la captura original para editarla después; una marca dudosa no impide guardar el paso. Si no se puede comprobar la vinculación, el paso queda pendiente. Nunca la reemplaces con una captura posterior a la acción. Al armar el borrador después de capturar, usa annotate_step para definir el recorte y los resaltados de cada paso con captura, usando como guía el rectángulo del objetivo que devuelve capture_step. El comando estricto record_step es un atajo opcional. Solo si capture_step no está disponible, toma capturas normales antes de actuar e identifica el botón o campo utilizado. Escribe una instrucción clara para cada paso. Esas capturas no se añaden al borrador editable. No uses esta alternativa si se rechaza la captura. Completa el flujo que se documenta, incluido enviar sus formularios; pregúntame antes de hacer cualquier cosa fuera de él."
        }
        "Ask the agent to do something here · Return sends" => {
            "Pide al agente algo en esta página · Return envía"
        }
        "An agent is driving this page · take it back" => {
            "Un agente controla esta página · recupera el control"
        }
        "Where this page keeps its cookies and sign-ins" => {
            "Dónde se guardan las cookies y sesiones de esta página"
        }
        "Reload" => "Recargar",
        "Open in your browser" => "Abrir en tu navegador",
        "Float" => "Separar",
        "Dock to the right" => "Acoplar a la derecha",
        "Suspended by layout" => "En pausa por falta de espacio",
        "Restore" => "Restaurar",
        "Restore · Esc" => "Restaurar · Esc",
        "Maximize" => "Maximizar",
        "Hide · it stays in the top bar" => "Ocultar · sigue en la barra superior",
        "Close" => "Cerrar",
        "Pages with the same profile share cookies and sign-ins. Agents open theirs in Agent." => {
            "Las páginas del mismo perfil comparten cookies y sesiones. Los agentes abren las suyas en el perfil Agente."
        }
        "New profile…" => "Nuevo perfil…",
        "Clear website data…" => "Borrar datos de sitios web…",
        "Name the new profile; press Return to use it." => {
            "Ponle un nombre al perfil y pulsa Intro para usarlo."
        }
        "Clear website data in {name}?" => "¿Borrar los datos de sitios web de {name}?",
        "Sites using it sign you out and forget their settings. Pages using it reload." => {
            "Los sitios de este perfil cerrarán tu sesión y olvidarán sus ajustes. Las páginas se recargarán."
        }
        "Clear" => "Borrar",
        "Shared" => "Compartido",
        "Agent" => "Agente",
        "Private" => "Privado",
        "Session" => "Sesión",
        "Profile" => "Perfil",
        "Close tab · the device keeps running" => "Cerrar pestaña · el dispositivo seguirá activo",
        "Open a simulator or emulator" => "Abrir un simulador o emulador",
        "Shut down {name}" => "Apagar {name}",
        "Hide · devices keep running" => "Ocultar · los dispositivos seguirán activos",
        "No simulators or emulators yet: install Xcode (iOS) or Android Studio and create a virtual device." => {
            "Aún no hay simuladores ni emuladores. Instala Xcode (iOS) o Android Studio y crea un dispositivo virtual."
        }
        "Booting" => "Iniciando",
        "Running" => "En ejecución",
        "{name} is off." => "{name} está apagado.",
        "Start" => "Iniciar",
        "Starting {name}…" => "Iniciando {name}…",
        "Starting the device hub…" => "Iniciando el centro de dispositivos…",
        "Turn on Use devices to see simulators and emulators here, live and touchable." => {
            "Activa Usar dispositivos para ver y manejar simuladores y emuladores en vivo aquí."
        }
        "Configuration → Emulators" => "Configuración → Emuladores",
        "now" => "ahora",
        "session no longer open" => "sesión ya no disponible",
        "The session that sent this is no longer open: its pane shows another one now." => {
            "La sesión que envió esta notificación ya no está abierta: su panel muestra otra sesión."
        }
        "pane closed" => "panel cerrado",
        "The pane that sent this notification was closed." => {
            "El panel que envió esta notificación se cerró."
        }
        "{count} new" => "{count} sin leer",
        "Mark all read" => "Marcar todas como leídas",
        "No notifications" => "No hay notificaciones",
        "Time for some water" => "Hora de tomar agua",
        "Time for an active break" => "Hora de una pausa activa",
        "Stand up, stretch, and clear your head." => "Levántate, estírate y despeja la mente.",
        "A glass now, and another in {interval}." => "Un vaso ahora y otro en {interval}.",
        "a while" => "un rato",
        "Search memory (Enter)" => "Buscar en la memoria (Intro)",
        "Nothing remembered for this project yet. el Gentleman saves decisions, bugs and discoveries here as you work." => {
            "Aún no hay recuerdos de este proyecto. el Gentleman guarda aquí decisiones, errores y hallazgos mientras trabajas."
        }
        "No memories match." => "No hay recuerdos que coincidan.",
        "Load older memories" => "Cargar recuerdos anteriores",
        "Sync" => "Sincronizar",
        "Run engram sync here: export this project's new memories to .engram/" => {
            "Ejecutar engram sync aquí: exporta los recuerdos nuevos de este proyecto a .engram/"
        }
        "Engram sync finished." => "Engram sync terminó.",
        "Engram is not installed." => "Engram no está instalado.",
        "engram sync failed ({status})" => "engram sync falló ({status})",
        "git ignores .engram/ ({rule}), so this sync won't be shared through the repository." => {
            "git ignora .engram/ ({rule}), así que este sync no se compartirá por el repositorio."
        }
        "Stop ignoring" => "Dejar de ignorar",
        "Append !.engram/ to the repository's .gitignore" => {
            "Agregar !.engram/ al .gitignore del repositorio"
        }
        "This folder is not in a git repository." => "Esta carpeta no está en un repositorio git.",
        "Added !.engram/ to .gitignore: commit .engram/ to share these memories." => {
            "Se agregó !.engram/ al .gitignore: haz commit de .engram/ para compartir estos recuerdos."
        }
        "Added !.engram/ to .gitignore, but {rule} still ignores it: change that rule by hand." => {
            "Se agregó !.engram/ al .gitignore, pero {rule} todavía lo ignora: cambia esa regla a mano."
        }
        "{count} revision" => "{count} revisión",
        "{count} revisions" => "{count} revisiones",
        "What" => "Qué",
        "Why" => "Por qué",
        "Where" => "Dónde",
        "Learned" => "Aprendizajes",
        "Memory" => "Memoria",
        "Engram · all projects" => "Engram · todos los proyectos",
        "This project" => "Este proyecto",
        "All projects" => "Todos los proyectos",
        "Describe a mood…" => "Describe un ambiente…",
        "Music" => "Música",
        "Composed live by gentle-stream" => "Compuesta en vivo por gentle-stream",
        "Stop the music" => "Detener la música",
        "Start music" => "Iniciar la música",
        "Pause" => "Pausar",
        "Play" => "Reproducir",
        "Next piece, same mood" => "Siguiente pieza, mismo ambiente",
        "Music volume" => "Volumen de la música",
        "Starting the player…" => "Iniciando el reproductor…",
        "Composing “{mood}”…" => "Componiendo «{mood}»…",
        "Install Gentle Shell first: it reads the mood." => {
            "Instala Gentle Shell primero: interpreta el ambiente que describes."
        }
        "Now playing {name}" => "Reproduciendo {name}",
        "Any language; Gentle Shell's model reads it." => {
            "Escribe en cualquier idioma; el modelo de Gentle Shell lo interpreta."
        }
        "Design canvas" => "Lienzo de diseño",
        "The browser could not find the app's window." => {
            "El navegador no pudo encontrar la ventana de la app."
        }
        "The browser could not start: {error}" => "El navegador no pudo iniciarse: {error}",
        "The browser could not start: {error}. It needs the Microsoft Edge WebView2 Runtime." => {
            "El navegador no pudo iniciarse: {error}. Necesita Microsoft Edge WebView2 Runtime."
        }
        "The browser could not start GTK: {error}" => "El navegador no pudo iniciar GTK: {error}",
        "The browser could not start: {error}. It needs WebKitGTK 4.1." => {
            "El navegador no pudo iniciarse: {error}. Necesita WebKitGTK 4.1."
        }
        "The in-app browser needs an X11 session; on Wayland the canvas opens in your browser." => {
            "El navegador integrado necesita una sesión de X11. En Wayland, el lienzo se abre en tu navegador."
        }
        "Open an agent to insert paths into its prompt." => {
            "Abre un agente para insertar rutas en su mensaje."
        }
        "That isn't a theme file: it needs at least a \"name\"." => {
            "No es un archivo de tema: necesita al menos un campo \"name\"."
        }
        "There's no data folder to keep themes in." => {
            "No hay una carpeta de datos donde guardar los temas."
        }
        "This theme has no file." => "Este tema no tiene un archivo.",
        "Engram is not running. Gentle Shell starts it with the first session." => {
            "Engram no está en ejecución. Gentle Shell lo inicia con la primera sesión."
        }
        "Engram answered {status} without JSON" => "Engram respondió con {status} sin JSON",
        "Engram answered {status}" => "Engram respondió con {status}",
        "Turn on Use devices in Configuration → Emulators first." => {
            "Primero activa Usar dispositivos en Configuración → Emuladores."
        }
        "No free port for the device hub: {error}" => {
            "No hay un puerto libre para el centro de dispositivos: {error}"
        }
        "This system has no app data folder." => {
            "Este sistema no tiene una carpeta de datos para la app."
        }
        "Couldn't create {path}: {error}" => "No se pudo crear {path}: {error}",
        "Couldn't open the hub's log: {error}" => {
            "No se pudo abrir el registro del centro de dispositivos: {error}"
        }
        "The device hub didn't start: {error}" => "El centro de dispositivos no se inició: {error}",
        "The device hub stopped ({status}). {last}" => {
            "El centro de dispositivos se detuvo ({status}). {last}"
        }
        "The device hub didn't answer in time; see devices/hub.log." => {
            "El centro de dispositivos no respondió a tiempo. Consulta devices/hub.log."
        }
        "The device hub didn't answer: {error}" => {
            "El centro de dispositivos no respondió: {error}"
        }
        "The device hub's answer is unreadable: {error}" => {
            "No se puede leer la respuesta del centro de dispositivos: {error}"
        }
        "The device hub's list is unreadable: {error}" => {
            "No se puede leer la lista del centro de dispositivos: {error}"
        }
        "The device hub refused." => "El centro de dispositivos rechazó la solicitud.",
        "This system has no home or app data folder." => {
            "Este sistema no tiene una carpeta personal ni de datos de aplicaciones."
        }
        "{path} already exists and isn't Osdy Code Desktop's; remove it first." => {
            "{path} ya existe y no pertenece a Osdy Code Desktop; elimínalo primero."
        }
        "Could not write {path}: {error}" => "No se pudo escribir {path}: {error}",
        "Could not run PowerShell: {error}" => "No se pudo ejecutar PowerShell: {error}",
        "Could not add {path} to your PATH: {error}" => {
            "No se pudo agregar {path} a tu PATH: {error}"
        }
        "ocd is installed. Type ocd in any folder to open it here." => {
            "ocd está instalado. Escribe ocd en cualquier carpeta para abrirla aquí."
        }
        "ocd is installed. Open a new terminal and type ocd in any folder." => {
            "ocd está instalado. Abre una terminal nueva y escribe ocd en cualquier carpeta."
        }
        "ocd is installed in {path}, which isn't on your PATH yet: add it in your shell profile." => {
            "ocd está instalado en {path}, que aún no está en tu PATH. Agrégalo en el perfil de tu shell."
        }
        "gentle-stream didn't start: {error}" => "gentle-stream no se inició: {error}",
        "gentle-stream didn't answer in time." => "gentle-stream no respondió a tiempo.",
        "gentle-stream didn't answer" => "gentle-stream no respondió",
        "gentle-stream failed" => "gentle-stream falló",
        "Asks before risky actions" => "Pide permiso antes de acciones de riesgo",
        "A classifier decides with the conversation's context" => {
            "Un clasificador decide según el contexto de la conversación"
        }
        "Ordinary work runs freely; destructive confirmations remain" => {
            "El trabajo habitual se ejecuta sin pedir permiso; las acciones destructivas aún requieren confirmación"
        }
        "No permission prompts; private paths stay blocked" => {
            "No se pide permiso; las rutas privadas siguen bloqueadas"
        }
        "job {id}" => "tarea {id}",
        "exit {code}" => "salida {code}",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use crate::i18n::{Language, tr};

    #[test]
    fn manual_editor_labels_translate_to_spanish() {
        for (english, spanish) in [
            ("Edit manual", "Editar manual"),
            ("Select", "Seleccionar"),
            ("Rectangle", "Rectángulo"),
            ("Arrow", "Flecha"),
            ("Number", "Número"),
            ("Text", "Texto"),
            ("Crop", "Recorte"),
            ("Label text", "Texto de la etiqueta"),
            (
                "A capture can have at most 16 marks.",
                "Una captura admite hasta 16 marcas.",
            ),
            (
                "Use up to 40 characters on one line.",
                "Usá hasta 40 caracteres en una sola línea.",
            ),
            (
                "This edit would exceed the manual draft size limit.",
                "Este cambio superaría el límite de tamaño del borrador del manual.",
            ),
            (
                "No recorded steps yet.",
                "Todavía no hay pasos registrados.",
            ),
            ("Capture verification", "Verificación de la captura"),
            ("Pending verification", "Pendiente"),
            ("Verified automatically", "Verificada automáticamente"),
            ("Verified by you", "Verificada por vos"),
            ("Confirm this capture", "Confirmar esta captura"),
            ("Remove confirmation", "Quitar confirmación"),
            ("No image", "Sin imagen"),
            ("No capture", "Sin captura"),
            ("Add card", "Agregar tarjeta"),
            ("Could not add card.", "No se pudo agregar la tarjeta."),
            ("Previous", "Anterior"),
            ("Next", "Siguiente"),
            ("Title", "Título"),
            ("Process title", "Título del proceso"),
            ("Process description", "Descripción del proceso"),
            ("Instruction", "Instrucción"),
            ("Notes", "Notas"),
            ("Unsaved changes", "Cambios sin guardar"),
            ("Save", "Guardar"),
            ("Saved", "Guardado"),
            ("Close without saving", "Cerrar sin guardar"),
            ("Cancel", "Cancelar"),
            ("Open without saving", "Abrir sin guardar"),
            (
                "The manual draft has unsaved changes.",
                "El borrador del manual tiene cambios sin guardar.",
            ),
            (
                "Could not save manual draft.",
                "No se pudo guardar el borrador del manual.",
            ),
        ] {
            assert_eq!(tr(Language::English, english), english);
            assert_eq!(tr(Language::Spanish, english), spanish);
        }
    }

    #[test]
    fn shell_tools_translate_menu_and_browser_text_without_changing_english() {
        for (english, spanish) in [
            ("Reopen Closed Pane", "Reabrir panel cerrado"),
            ("Profile name", "Nombre del perfil"),
            ("Generate manual", "Generar manual"),
            (
                "The browser could not start: {error}. It needs the Microsoft Edge WebView2 Runtime.",
                "El navegador no pudo iniciarse: {error}. Necesita Microsoft Edge WebView2 Runtime.",
            ),
        ] {
            assert_eq!(tr(Language::English, english), english);
            assert_eq!(tr(Language::Spanish, english), spanish);
        }
    }
}

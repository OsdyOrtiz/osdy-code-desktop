//! Spanish text of the Database screen.

pub(super) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        // Its place in the window.
        "Workspaces and their tabs ({shortcut})" => {
            "Espacios de trabajo y sus pestañas ({shortcut})"
        }
        "SQL Server: queries and objects ({shortcut})" => {
            "SQL Server: consultas y objetos ({shortcut})"
        }
        "SQL Server · a script is running or a transaction is open ({shortcut})" => {
            "SQL Server · hay un script en ejecución o una transacción abierta ({shortcut})"
        }
        "The window couldn't be opened: {error}" => "No se pudo abrir la ventana: {error}",
        "Bring back" => "Devolver",
        "Show it in the main window again" => "Mostrarla otra vez en la ventana principal",
        // Connections.
        "New connection…" => "Nueva conexión…",
        "Connecting…" => "Conectando…",
        "SQL Server connections" => "Conexiones a SQL Server",
        "New connection" => "Nueva conexión",
        "Connections…" => "Conexiones…",
        "Back to the script" => "Volver al script",
        "No connections yet. Create one with New connection." => {
            "Todavía no hay conexiones. Crea una con Nueva conexión."
        }
        "Connect" => "Conectar",
        "Connecting to {server}…" => "Conectando con {server}…",
        "Production" => "Producción",
        "Delete the connection “{name}”?" => "¿Eliminar la conexión “{name}”?",
        "Its saved password is deleted too. The server isn't touched." => {
            "También se elimina la contraseña guardada. El servidor no cambia."
        }
        "The saved connections can't be read. Nothing is saved over them." => {
            "No se pueden leer las conexiones guardadas. No se guardará nada encima."
        }
        "The connection wasn't saved: {error}" => "No se guardó la conexión: {error}",
        "The connection wasn't deleted: {error}" => "No se eliminó la conexión: {error}",
        "The credential store didn't take the change to the password: {error}" => {
            "El almacén de credenciales no aceptó el cambio de contraseña: {error}"
        }
        "The saved password wasn't deleted: {error}" => {
            "No se eliminó la contraseña guardada: {error}"
        }
        "The saved password can't be read: {error}. Type it to connect." => {
            "No se puede leer la contraseña guardada: {error}. Escríbela para conectar."
        }
        // The connect form.
        "Optional: the login's default" => "Opcional: la predeterminada del inicio de sesión",
        "host, host,1433 or host\\instance" => "host, host,1433 o host\\instancia",
        "SQL login" => "Usuario de SQL",
        "Windows / Active Directory" => "Windows / Active Directory",
        "User" => "Usuario",
        "Password" => "Contraseña",
        "Save the password in this computer's credential store" => {
            "Guardar la contraseña en el almacén de credenciales de este equipo"
        }
        "Uses the Windows account you are signed in with." => {
            "Usa la cuenta de Windows con la que iniciaste sesión."
        }
        "Uses this computer's current Kerberos ticket: get one with “kinit user@DOMAIN” in a terminal." => {
            "Usa el ticket de Kerberos actual de este equipo: consíguelo con “kinit usuario@DOMINIO” en un terminal."
        }
        "Encryption" => "Cifrado",
        "Mandatory" => "Obligatorio",
        "Strict" => "Estricto",
        "Trust the server certificate" => "Confiar en el certificado del servidor",
        "Someone on the network could pose as the server and read the password and the data." => {
            "Alguien en la red podría hacerse pasar por el servidor y leer la contraseña y los datos."
        }
        "Environment" => "Entorno",
        "Testing" => "Pruebas",
        "Development" => "Desarrollo",
        "Asks before changing anything." => "Pregunta antes de cambiar algo.",
        "Only asks before what can't be undone, like a DROP or a DELETE without WHERE." => {
            "Solo pregunta ante lo irreversible, como un DROP o un DELETE sin WHERE."
        }
        "The connection has no mark. Only asks before what can't be undone, like a DROP or a DELETE without WHERE." => {
            "La conexión queda sin marca. Solo pregunta ante lo irreversible, como un DROP o un DELETE sin WHERE."
        }
        // The assistant's memory, in the form and in its card.
        "Also use the memory of the project…" => "Usar también la memoria del proyecto…",
        "The assistant can read that project's memories while it is on this connection, and what it reads goes to your model's provider. It never writes in it." => {
            "El asistente podrá leer las memorias de ese proyecto mientras esté en esta conexión, y lo que lee va al proveedor de tu modelo. Nunca escribe en él."
        }
        "“{project}” isn't in Engram any more, so the assistant finds nothing there." => {
            "“{project}” ya no está en Engram, así que el asistente no encuentra nada ahí."
        }
        "The projects can't be read: {why}" => "No se pueden leer los proyectos: {why}",
        "It keeps decisions and preferences in Engram. Those it uses go to your model's provider." => {
            "Guarda decisiones y preferencias en Engram. Las que usa van al proveedor de tu modelo."
        }
        "It has no memory: {why}" => "No tiene memoria: {why}",
        "Its memory is off." => "Su memoria está apagada.",
        "Turn memory on" => "Activar memoria",
        "Turn memory off" => "Apagar memoria",
        "This Engram is too old: it needs 3.9 or later." => {
            "Este Engram es muy antiguo: se necesita la versión 3.9 o posterior."
        }
        "Engram didn't answer as expected." => "Engram no respondió como se esperaba.",
        "The choice wasn't saved: {error}" => "No se guardó la elección: {error}",
        "Saved in its memory" => "Guardado en su memoria",
        "Changed in its memory" => "Cambiado en su memoria",
        "Undone: the note is as it was" => "Deshecho: la nota quedó como estaba",
        "Undone: it isn't kept" => "Deshecho: no se guarda",
        "Engram stopped answering: this may have been saved" => {
            "Engram dejó de responder: puede que esto se haya guardado"
        }
        "It wasn't undone: {why}" => "No se deshizo: {why}",
        "The note changed since: look at it in Memory." => {
            "La nota cambió después: mírala en Memoria."
        }
        "For any database" => "Para cualquier base de datos",
        "See it in Memory" => "Ver en Memoria",
        "Turquoise" => "Turquesa",
        "No color" => "Sin color",
        "Production is always red, and nothing else can be." => {
            "Producción siempre va en rojo, y ninguna otra puede usarlo."
        }
        "This is how it looks" => "Así se ve",
        "Type the server's name or address." => "Escribe el nombre o la dirección del servidor.",
        "The port is a number from 1 to 65535." => "El puerto es un número del 1 al 65535.",
        "Type the user." => "Escribe el usuario.",
        "Type the password." => "Escribe la contraseña.",
        // Why there is no connection.
        "The server refused the sign-in. Check the user, the password and the database." => {
            "El servidor rechazó el inicio de sesión. Revisa el usuario, la contraseña y la base de datos."
        }
        "This computer can't verify the server's certificate. If you know the server, edit the connection and turn on “Trust the server certificate”." => {
            "Este equipo no puede verificar el certificado del servidor. Si conoces el servidor, edita la conexión y activa “Confiar en el certificado del servidor”."
        }
        "The server can't be reached. Check its name and port, that it accepts remote TCP/IP connections and that no firewall blocks them." => {
            "No se puede llegar al servidor. Revisa el nombre y el puerto, que acepte conexiones remotas por TCP/IP y que ningún firewall las bloquee."
        }
        "Windows couldn't sign you in to this server. Check that your account can use it." => {
            "Windows no pudo iniciar sesión en este servidor. Comprueba que tu cuenta tenga acceso."
        }
        "There is no valid Kerberos ticket for this server. Get one with “kinit user@DOMAIN” in a terminal and connect again." => {
            "No hay un ticket de Kerberos válido para este servidor. Consíguelo con “kinit usuario@DOMINIO” en un terminal y vuelve a conectar."
        }
        "The server took too long to answer." => "El servidor tardó demasiado en responder.",
        "The connection failed." => "Falló la conexión.",
        "The connection closed: the driver stops a script after 10,000 statements in a row that answer nothing, like a loop of assignments. Changes made outside a transaction stay." => {
            "La conexión se cerró: el controlador detiene un script tras 10.000 instrucciones seguidas que no responden nada, como un bucle de asignaciones. Los cambios hechos fuera de una transacción se conservan."
        }
        "The connection was lost. Changes made outside a transaction stay; an open transaction was undone." => {
            "Se perdió la conexión. Los cambios hechos fuera de una transacción se conservan; una transacción abierta se deshizo."
        }
        "Reconnect" => "Reconectar",
        "Disconnect from the server?" => "¿Desconectar del servidor?",
        "Disconnect anyway" => "Desconectar igualmente",
        "A script is running and will stop. What it already did outside a transaction stays." => {
            "Hay un script en ejecución y se detendrá. Lo que ya hizo fuera de una transacción se conserva."
        }
        "The changes of an open transaction are undone. Run COMMIT first to keep them." => {
            "Los cambios de una transacción abierta se deshacen. Ejecuta antes COMMIT para conservarlos."
        }
        "The script didn't run: its query changed database or lost its connection while the question was open. Run it again." => {
            "El script no se ejecutó: su consulta cambió de base de datos o perdió la conexión mientras la pregunta estaba abierta. Vuelve a ejecutarlo."
        }
        "What it already did outside a transaction stays." => {
            "Lo que ya hizo fuera de una transacción se conserva."
        }
        // The queries.
        "Query {number}" => "Consulta {number}",
        "New query ({shortcut})" => "Consulta nueva ({shortcut})",
        "Close “{name}”?" => "¿Cerrar “{name}”?",
        "Its script has changes that aren't saved." => "Su script tiene cambios sin guardar.",
        "Its script is running and will stop." => "Su script se está ejecutando y se detendrá.",
        "Its open transaction is undone. Run COMMIT first to keep the changes." => {
            "Su transacción abierta se deshace. Ejecuta antes COMMIT para conservar los cambios."
        }
        // The database of a query.
        "The database this query runs in" => "La base de datos en la que se ejecuta esta consulta",
        "The login's own" => "La del inicio de sesión",
        "Search databases" => "Buscar base de datos",
        "No database matches." => "Ninguna base de datos coincide.",
        "The databases couldn't be read." => "No se pudieron leer las bases de datos.",
        "OFFLINE" => "Fuera de línea",
        "RESTORING" => "Restaurando",
        "RECOVERING" => "Recuperando",
        "RECOVERY_PENDING" => "Recuperación pendiente",
        "SUSPECT" => "Sospechosa",
        "EMERGENCY" => "Emergencia",
        // The script.
        "Run the selection, or everything ({shortcut} or F5)" => {
            "Ejecutar la selección, o todo ({shortcut} o F5)"
        }
        "Connect to a server to run the script." => {
            "Conéctate a un servidor para ejecutar el script."
        }
        "Open a SQL script" => "Abrir un script SQL",
        "Couldn't open {path}: {error}" => "No se pudo abrir {path}: {error}",
        "it is too large for the editor" => "es demasiado grande para el editor",
        "it isn't UTF-8 or UTF-16 text" => "no es texto UTF-8 ni UTF-16",
        "Discard the unsaved script?" => "¿Descartar el script sin guardar?",
        "Opening another file replaces it." => "Al abrir otro archivo se reemplaza.",
        // Editing it.
        "Edit the script" => "Editar el script",
        "Comment / uncomment" => "Comentar / descomentar",
        "Format" => "Dar formato",
        "The script stays as it was: a quote, a comment or a parenthesis without its other end can't be formatted safely." => {
            "El script queda como estaba: no se le puede dar formato con seguridad si a una comilla, un comentario o un paréntesis le falta su otro extremo."
        }
        "Find and replace" => "Buscar y reemplazar",
        "Run the selection" => "Ejecutar la selección",
        "Run everything" => "Ejecutar todo",
        "Indent" => "Aumentar sangría",
        "Outdent" => "Reducir sangría",
        "Find…" => "Buscar…",
        "Replace…" => "Reemplazar…",
        // What the completions are.
        "table" => "tabla",
        "view" => "vista",
        "schema" => "esquema",
        "procedure" => "procedimiento",
        "table function" => "función de tabla",
        "scalar function" => "función escalar",
        // The history and the favorites.
        "History and favorites" => "Historial y favoritos",
        "Favorites" => "Favoritos",
        "Search scripts" => "Buscar scripts",
        "No script matches." => "Ningún script coincide.",
        "The scripts you run are kept here, on this computer only." => {
            "Aquí se guardan los scripts que ejecutas, solo en este equipo."
        }
        "Save a script with the star over the editor to have it here." => {
            "Guarda un script con la estrella que está sobre el editor para tenerlo aquí."
        }
        "Error {number}" => "Error {number}",
        "Connection lost" => "Conexión perdida",
        "Open in a new query" => "Abrir en una consulta nueva",
        "Insert in this query" => "Insertar en esta consulta",
        "Save as favorite" => "Guardar como favorito",
        "Save as favorite…" => "Guardar como favorito…",
        "Rename…" => "Cambiar nombre…",
        "Rename the favorite" => "Cambiar el nombre del favorito",
        "Replace with this script" => "Reemplazar por este script",
        "Type a name for it." => "Escribe un nombre.",
        "Open in {database}" => "Abrir en {database}",
        "The passwords in this script aren't saved: asterisks go in their place." => {
            "Las contraseñas de este script no se guardan: en su lugar quedan asteriscos."
        }
        "The passwords of this script weren't kept: write them in place of the asterisks before running it." => {
            "Las contraseñas de este script no se guardaron: escríbelas en lugar de los asteriscos antes de ejecutarlo."
        }
        "Clear history" => "Borrar historial",
        "Clear the history of scripts?" => "¿Borrar el historial de scripts?",
        "The favorites stay. This can't be undone." => {
            "Los favoritos se conservan. Esta acción no se puede deshacer."
        }
        "This list can't be read. Nothing is saved over it." => {
            "No se puede leer esta lista. No se guardará nada encima."
        }
        "The scripts weren't saved: {error}" => "No se guardaron los scripts: {error}",
        "The history of scripts isn't being kept: {error}" => {
            "No se está guardando el historial de scripts: {error}"
        }
        // The question before running.
        "Run this script?" => "¿Ejecutar este script?",
        "Run anyway" => "Ejecutar igualmente",
        "Server {server}, database {database}." => "Servidor {server}, base de datos {database}.",
        "This connection is marked as production, and the script doesn't only read." => {
            "Esta conexión está marcada como producción y el script no es solo de lectura."
        }
        "Line {line}: DROP {kind} deletes it for good" => {
            "Línea {line}: DROP {kind} lo elimina para siempre"
        }
        "Line {line}: TRUNCATE TABLE deletes every row" => {
            "Línea {line}: TRUNCATE TABLE elimina todas las filas"
        }
        "Line {line}: DELETE without WHERE deletes every row" => {
            "Línea {line}: DELETE sin WHERE elimina todas las filas"
        }
        "Line {line}: UPDATE without WHERE changes every row" => {
            "Línea {line}: UPDATE sin WHERE cambia todas las filas"
        }
        "Line {line}: RESTORE replaces what the database holds now" => {
            "Línea {line}: RESTORE reemplaza el contenido actual de la base de datos"
        }
        "…and {count} more" => "…y {count} más",
        // Results.
        "Results" => "Resultados",
        "Waiting for results…" => "Esperando resultados…",
        "Run a script to see its results here." => {
            "Ejecuta un script para ver aquí sus resultados."
        }
        "The script returned no rows." => "El script no devolvió filas.",
        "No rows." => "Sin filas.",
        "Result {at} of {count}" => "Resultado {at} de {count}",
        "Showing the first {shown} of {total} rows" => {
            "Se muestran las primeras {shown} de {total} filas"
        }
        "Copy value" => "Copiar valor",
        "Copy row" => "Copiar fila",
        "Copy all with headers" => "Copiar todo con encabezados",
        "Export CSV…" => "Exportar CSV…",
        "Export Excel…" => "Exportar Excel…",
        "Ascending" => "Ascendente",
        "Descending" => "Descendente",
        "Copy every row with the headers" => "Copiar todas las filas con los encabezados",
        "{shown} of {count} rows" => "{shown} de {count} filas",
        "No rows contain “{text}”" => "Ninguna fila contiene “{text}”",
        "The filter only saw the first {shown} of {total} rows." => {
            "El filtro solo vio las primeras {shown} de {total} filas."
        }
        "Export to a CSV file" => "Exportar a un archivo CSV",
        "Export to an Excel workbook" => "Exportar a un libro de Excel",
        "Only the first {shown} of {total} rows were exported." => {
            "Solo se exportaron las primeras {shown} de {total} filas."
        }
        "{count} text was longer than an Excel cell and was cut." => {
            "{count} texto no cabía en una celda de Excel y se recortó."
        }
        "{count} texts were longer than an Excel cell and were cut." => {
            "{count} textos no cabían en una celda de Excel y se recortaron."
        }
        "{count} row affected" => "{count} fila afectada",
        "{count} rows affected" => "{count} filas afectadas",
        "Msg {number}, Level {level}, State {state}" => {
            "Mensaje {number}, nivel {level}, estado {state}"
        }
        ", Procedure {procedure}" => ", procedimiento {procedure}",
        ", Line {line}" => ", línea {line}",
        "Running…" => "Ejecutando…",
        "Stopping…" => "Deteniendo…",
        "Finished with errors" => "Finalizado con errores",
        "Open transaction" => "Transacción abierta",
        "COMMIT to keep the changes or ROLLBACK to undo them" => {
            "COMMIT para conservar los cambios o ROLLBACK para deshacerlos"
        }
        "Disconnected" => "Desconectado",
        "Encrypted connection: what goes to the server and comes back can't be read on the way" => {
            "Conexión cifrada: lo que va y vuelve del servidor no se puede leer en el camino"
        }
        "Login and session: {login}" => "Inicio de sesión y sesión: {login}",
        // Editing the rows of a result.
        "Edit the rows of this result" => "Editar las filas de este resultado",
        "Editing {table}. Nothing is written until you run the script." => {
            "Editando {table}. No se escribe nada hasta que ejecutes el script."
        }
        "Add row" => "Agregar fila",
        "Discard all" => "Descartar todo",
        "Review changes ({count})" => "Revisar cambios ({count})",
        "default" => "predeterminado",
        "by the server" => "del servidor",
        "Edit the value…" => "Editar el valor…",
        "Set NULL" => "Poner NULL",
        "Set the value" => "Poner el valor",
        "Undo this cell" => "Deshacer esta celda",
        "Undo this row" => "Deshacer esta fila",
        "Delete the row" => "Eliminar la fila",
        "{column} isn't a column of {table}: the query calculates it." => {
            "{column} no es una columna de {table}: la calcula la consulta."
        }
        "{column} can't be changed here: the server gives its values, it's twice in the result, or its type ({type}) can't be typed." => {
            "{column} no se puede cambiar aquí: sus valores los da el servidor, está dos veces en el resultado o su tipo ({type}) no se puede escribir."
        }
        "Its columns come from several tables. Select from only one to edit it." => {
            "Sus columnas vienen de varias tablas. Consulta solo una para editarla."
        }
        "It doesn't come straight from a table: a view, a synonym or a function can't be edited here." => {
            "No viene directamente de una tabla: aquí no se puede editar una vista, un sinónimo ni una función."
        }
        "Its table is on another server. Connect to it to edit it." => {
            "Su tabla está en otro servidor. Conéctate a él para editarla."
        }
        "Its columns are calculated. Select the table's own columns to edit them." => {
            "Sus columnas son calculadas. Selecciona las columnas propias de la tabla para editarlas."
        }
        "Its table has no primary key, so a row can't be told from another." => {
            "Su tabla no tiene clave primaria, así que no se puede distinguir una fila de otra."
        }
        "Add the primary key's column {columns} to the SELECT to edit it." => {
            "Agrega al SELECT la columna {columns} de la clave primaria para editarlo."
        }
        "Add the primary key's columns {columns} to the SELECT to edit it." => {
            "Agrega al SELECT las columnas {columns} de la clave primaria para editarlo."
        }
        "The type of the primary key's column {column} can't find its row again." => {
            "El tipo de la columna {column} de la clave primaria no permite volver a encontrar la fila."
        }
        "The server doesn't say where its columns come from." => {
            "El servidor no dice de dónde vienen sus columnas."
        }
        "Only the result of one plain SELECT can be edited. Select only that one and run it." => {
            "Solo se puede editar el resultado de un SELECT simple. Selecciona solo ese y ejecútalo."
        }
        "Connect to its server to edit it." => "Conéctate a su servidor para editarlo.",
        "Its table has changed since. Run the query again to edit it." => {
            "Su tabla cambió desde entonces. Vuelve a ejecutar la consulta para editarla."
        }
        "The connection opened in {now} and not in {database}, so nothing was done." => {
            "La conexión se abrió en {now} y no en {database}, así que no se hizo nada."
        }
        "The connection was lost." => "Se perdió la conexión.",
        "it can't be NULL" => "no puede ser NULL",
        "it isn't written as a {type}" => "no está escrito como un {type}",
        "it's out of the range of a {type}, or doesn't exist" => {
            "está fuera del rango de un {type} o no existe"
        }
        "a {type} doesn't keep that many decimals" => "un {type} no guarda tantos decimales",
        "the third decimal of a {type} can only be 0, 3 or 7" => {
            "el tercer decimal de un {type} solo puede ser 0, 3 o 7"
        }
        "Not compared with what you read, so a change someone else made there isn't noticed: {columns}." => {
            "No se comparan con lo que leíste, así que no se nota si alguien los cambió: {columns}."
        }
        "Columns of the table that aren't in the result, so a change someone else made there isn't noticed: {columns}." => {
            "Columnas de la tabla que no están en el resultado, así que no se nota si alguien las cambió: {columns}."
        }
        "it's longer than the {count} characters it holds" => {
            "supera los {count} caracteres que admite"
        }
        "it has a character that a script can't carry" => {
            "tiene un carácter que un script no puede llevar"
        }
        "There is nothing to write." => "No hay nada que escribir.",
        "The changes aren't of this result. Run the query again." => {
            "Los cambios no son de este resultado. Vuelve a ejecutar la consulta."
        }
        "{column}: the server gives its values." => "{column}: sus valores los da el servidor.",
        "{column}: what the server sent isn't all text, so this row can't be found again safely." => {
            "{column}: lo que envió el servidor no es todo texto, así que no se puede volver a encontrar esta fila con seguridad."
        }
        "This row isn't in the table: an outer join added it." => {
            "Esta fila no está en la tabla: la agregó un JOIN externo."
        }
        "This is the same row of the table as another changed one." => {
            "Es la misma fila de la tabla que otra ya cambiada."
        }
        "The changes to the rows that aren't written are lost." => {
            "Se pierden los cambios en las filas que no se escribieron."
        }
        "Lose the changes" => "Perder los cambios",
        "Stop editing?" => "¿Dejar de editar?",
        "Discard every change?" => "¿Descartar todos los cambios?",
        "Refresh the rows?" => "¿Actualizar las filas?",
        "Written. The query ran again, so these are the server's rows." => {
            "Escrito. La consulta se volvió a ejecutar: estas son las filas del servidor."
        }
        "These are the server's rows now." => "Estas son ahora las filas del servidor.",
        "Written, but the grid still has the rows from before." => {
            "Escrito, pero la cuadrícula todavía tiene las filas de antes."
        }
        "Nothing was written. The changes are still here." => {
            "No se escribió nada. Los cambios siguen aquí."
        }
        "It isn't known whether the changes were written. Refresh to see what the server has." => {
            "No se sabe si los cambios se escribieron. Actualiza para ver lo que tiene el servidor."
        }
        "The query gives other columns now: run it again." => {
            "La consulta ahora da otras columnas: vuelve a ejecutarla."
        }
        "The rows couldn't be read again: {error}" => {
            "No se pudieron volver a leer las filas: {error}"
        }
        // The object explorer.
        "Databases" => "Bases de datos",
        "System Databases" => "Bases de datos del sistema",
        "Security" => "Seguridad",
        "Logins" => "Inicios de sesión",
        "Server Roles" => "Roles de servidor",
        "Tables" => "Tablas",
        "Views" => "Vistas",
        "Synonyms" => "Sinónimos",
        "Programmability" => "Programación",
        "Stored Procedures" => "Procedimientos almacenados",
        "Functions" => "Funciones",
        "Database Triggers" => "Desencadenadores de base de datos",
        "Types" => "Tipos",
        "Sequences" => "Secuencias",
        "Users" => "Usuarios",
        "Roles" => "Roles",
        "Schemas" => "Esquemas",
        "Columns" => "Columnas",
        "Keys" => "Claves",
        "Constraints" => "Restricciones",
        "Triggers" => "Desencadenadores",
        "Indexes" => "Índices",
        "Parameters" => "Parámetros",
        "no access" => "sin acceso",
        "Filter objects" => "Filtrar objetos",
        "disabled" => "deshabilitado",
        "Nothing here" => "No hay nada aquí",
        "Nothing open here matches the filter." => {
            "Nada de lo abierto aquí coincide con el filtro."
        }
        "Click to retry" => "Haz clic para reintentar",
        "Hide the object explorer" => "Ocultar el explorador de objetos",
        "Show the object explorer" => "Mostrar el explorador de objetos",
        "The explorer has no connection to the server. The script keeps its own." => {
            "El explorador no tiene conexión con el servidor. El script conserva la suya."
        }
        "Script as" => "Generar script",
        "DROP and CREATE" => "DROP y CREATE",
        "Edit top 200 rows" => "Editar las primeras 200 filas",
        "New table…" => "Nueva tabla…",
        "New view…" => "Nueva vista…",
        "New stored procedure…" => "Nuevo procedimiento almacenado…",
        "New scalar function…" => "Nueva función escalar…",
        "New table function…" => "Nueva función de tabla…",
        "New trigger…" => "Nuevo desencadenador…",
        "New index…" => "Nuevo índice…",
        "New schema…" => "Nuevo esquema…",
        "New synonym…" => "Nuevo sinónimo…",
        "New sequence…" => "Nueva secuencia…",
        "Select top 1000 rows" => "Seleccionar las primeras 1000 filas",
        "“{name}” can't be scripted: its definition is encrypted or not visible to this login." => {
            "No se puede generar el script de “{name}”: su definición está cifrada o este inicio de sesión no puede verla."
        }
        "Copy name" => "Copiar nombre",
        "New query" => "Nueva consulta",
        "Use this database" => "Usar esta base de datos",
        "New database…" => "Nueva base de datos…",
        "Restore…" => "Restaurar…",
        "Back up…" => "Hacer copia de seguridad…",
        "New login…" => "Nuevo inicio de sesión…",
        "New user…" => "Nuevo usuario…",
        "Properties…" => "Propiedades…",
        "Permissions…" => "Permisos…",
        // The diagram.
        "Diagram…" => "Diagrama…",
        "Diagram of its relations" => "Diagrama de sus relaciones",
        "Diagram · {database}" => "Diagrama · {database}",
        "Tables…" => "Tablas…",
        "Search a table and choose which are drawn" => {
            "Buscar una tabla y elegir cuáles se dibujan"
        }
        "Search tables" => "Buscar tablas",
        "No table matches." => "Ninguna tabla coincide.",
        "{count} column" => "{count} columna",
        "Every table" => "Todas las tablas",
        "Related" => "Relacionadas",
        "Only the selected table and the ones related to it" => {
            "Solo la tabla seleccionada y las relacionadas con ella"
        }
        "Copy as Mermaid" => "Copiar como Mermaid",
        "Showing {shown} of {count} tables." => "Se muestran {shown} de {count} tablas.",
        "A diagram takes {count} at most." => "Un diagrama admite {count} como máximo.",
        "{count} relations don't fit." => "{count} relaciones no caben.",
        "The database has more than what could be read." => {
            "La base de datos tiene más de lo que se pudo leer."
        }
        "This database has no tables." => "Esta base de datos no tiene tablas.",
        "No tables" => "Sin tablas",
        "Reading the tables…" => "Leyendo las tablas…",
        "The tables couldn't be read." => "No se pudieron leer las tablas.",
        "The database couldn't be read again: this may not be how it is now." => {
            "No se pudo volver a leer la base de datos: puede que ya no sea así."
        }
        "The rest of the script didn't run: the batch with its USE failed, and what follows could be for another database than “{database}”, the one in use now." => {
            "El resto del script no se ejecutó: falló el lote que tiene su USE, y lo que sigue podría ser para otra base de datos que “{database}”, la que está en uso ahora."
        }
        // Closing and quitting.
        "{count} script running in a database" => {
            "{count} script en ejecución en una base de datos"
        }
        "{count} scripts running in databases" => "{count} scripts en ejecución en bases de datos",
        "What a database script did outside a transaction stays, and a restore stopped halfway leaves its database unusable until it is restored again." => {
            "Lo que un script de base de datos hizo fuera de una transacción se conserva, y una restauración interrumpida a medias deja su base de datos inutilizable hasta que se vuelva a restaurar."
        }
        "{count} open transaction in a database is undone." => {
            "Se deshace {count} transacción abierta en una base de datos."
        }
        "{count} open transactions in databases are undone." => {
            "Se deshacen {count} transacciones abiertas en bases de datos."
        }
        "Changes to rows not written in {count} result are lost." => {
            "Se pierden los cambios en filas sin escribir de {count} resultado."
        }
        "Changes to rows not written in {count} results are lost." => {
            "Se pierden los cambios en filas sin escribir de {count} resultados."
        }
        "Close anyway" => "Cerrar igualmente",
        // Ending a transaction, and taking a database offline.
        "Line {line}: the database stops being available to others, or cuts them off" => {
            "Línea {line}: la base de datos deja de estar disponible para los demás, o los desconecta"
        }
        "Commit changes" => "Confirmar",
        "Undo changes" => "Deshacer",
        "Keep the changes of the transaction (COMMIT)" => {
            "Conservar los cambios de la transacción (COMMIT)"
        }
        "Undo everything the transaction did (ROLLBACK)" => {
            "Deshacer todo lo que hizo la transacción (ROLLBACK)"
        }
        "Commit the transaction?" => "¿Confirmar la transacción?",
        "This connection is marked as production, and its changes stay for good." => {
            "Esta conexión está marcada como producción y sus cambios quedan de forma definitiva."
        }
        "Undo the transaction?" => "¿Deshacer la transacción?",
        "Everything done in it is lost." => "Se pierde todo lo que se hizo en ella.",
        "Nothing was done: that transaction isn't open any more, or its query is running." => {
            "No se hizo nada: esa transacción ya no está abierta, o su consulta se está ejecutando."
        }
        "{query} (open transaction)" => "{query} (transacción abierta)",
        "the object explorer" => "el explorador de objetos",
        "Take offline…" => "Poner fuera de línea…",
        "Bring online…" => "Poner en línea…",
        "Tasks" => "Tareas",
        // Detaching a database.
        "Detach…" => "Separar…",
        "Detach “{name}”" => "Separar “{name}”",
        "The database disappears from the server. Its files aren't deleted: to use it again, it has to be attached with them." => {
            "La base de datos desaparece del servidor. Sus archivos no se borran: para volver a usarla hay que adjuntarla con ellos."
        }
        "Reading where its files are…" => "Leyendo dónde están sus archivos…",
        "Its files, on the server. Write down where they are:" => {
            "Sus archivos, en el servidor. Anota dónde están:"
        }
        "This login can't see where its files are. Find out before detaching it: without them it can't be attached again." => {
            "Este inicio de sesión no puede ver dónde están sus archivos. Averígualo antes de separarla: sin ellos no se puede volver a adjuntar."
        }
        "While someone is using it the script fails after about 20 seconds and changes nothing." => {
            "Mientras alguien la use, el script falla a los 20 segundos, más o menos, y no cambia nada."
        }
        "“{name}” couldn't be opened to everyone again and may still be in SINGLE_USER: only one connection can use it, maybe someone else's already. Run this on the server to open it:" => {
            "No se pudo volver a abrir “{name}” a todos y puede que siga en SINGLE_USER: solo una conexión puede usarla, y quizá ya sea la de otra persona. Ejecuta esto en el servidor para abrirla:"
        }
        // Attaching a database.
        "Attach…" => "Adjuntar…",
        "Attach a database" => "Adjuntar una base de datos",
        "Main file of the database (.mdf)" => "Archivo principal de la base de datos (.mdf)",
        "Browse the server" => "Buscar en el servidor",
        "Read: “{name}”, {files}" => "Leído: “{name}”, {files}",
        "Detached recently from this app, on this server" => {
            "Separadas hace poco desde esta app, en este servidor"
        }
        "That file is already of “{name}”, which is on this server." => {
            "Ese archivo ya es de “{name}”, que está en este servidor."
        }
        "already of “{name}”" => "ya es de “{name}”",
        "The server can't find that file, or the account it runs as can't see it." => {
            "El servidor no encuentra ese archivo, o la cuenta con la que corre no puede verlo."
        }
        "Its other files couldn't be read from it: type where they are." => {
            "No se pudo leer de él qué otros archivos tiene: escribe dónde están."
        }
        "Add a data file" => "Agregar un archivo de datos",
        "The other files the database needs, on the server" => {
            "Los demás archivos que pide la base de datos, en el servidor"
        }
        "Found" => "Encontrado",
        "Not there" => "No está",
        "Looking…" => "Buscando…",
        "Not checked" => "Sin comprobar",
        "Make a new log" => "Crear un registro nuevo",
        "It only works if the database was closed cleanly, as detaching it does. What was only in the lost log doesn't come back, and the database can't be restored to a point in time until a full backup is made." => {
            "Solo funciona si la base se cerró bien, como al separarla. Lo que solo estaba en el registro perdido no vuelve, y ya no se puede restaurar a un momento exacto hasta hacer una copia de seguridad completa."
        }
        "Attach as" => "Adjuntar como",
        "The database is from {from}. Attaching it upgrades it to {to}, this server's, and it can't be attached to an earlier one any more." => {
            "La base es de {from}. Al adjuntarla se actualiza a {to}, el de este servidor, y ya no se podrá adjuntar en uno anterior."
        }
        "Reading the folder…" => "Leyendo la carpeta…",
        "There are no folders or .mdf files here." => "No hay carpetas ni archivos .mdf aquí.",
        "Only the server's folders and .mdf files are shown." => {
            "Solo se muestran las carpetas y los archivos .mdf del servidor."
        }
        "This login can't see the server's folders. Type the file's whole path, ending in .mdf." => {
            "Este inicio de sesión no puede ver las carpetas del servidor. Escribe la ruta completa del archivo, terminada en .mdf."
        }
        "This server keeps its data in" => "Este servidor guarda los datos en",
        "Start there" => "Empezar por ahí",
        "Read the file to know which others it needs." => {
            "Lee el archivo para saber qué otros necesita."
        }
        "Looking for its files on the server…" => "Buscando sus archivos en el servidor…",
        "A data file is missing: without it the database can't be attached. Type where it is now." => {
            "Falta un archivo de datos: sin él no se puede adjuntar. Escribe dónde está ahora."
        }
        "The log is missing: type where it is now, or check that a new one is made." => {
            "Falta el registro: escribe dónde está ahora o marca que se cree uno nuevo."
        }
        "There is already a database “{name}” on the server: type another name." => {
            "Ya hay una base de datos “{name}” en el servidor: escribe otro nombre."
        }
        "If it is stopped or fails, nothing is attached." => {
            "Si se detiene o falla, no se adjunta nada."
        }
        "“{name}” is on the server now, with {files}." => {
            "“{name}” ya está en el servidor, con {files}."
        }
        "Make a full backup now: the earlier ones can't be continued any more." => {
            "Haz ahora una copia de seguridad completa: las anteriores ya no se pueden continuar."
        }
        "The server isn't allowed to open the file." => {
            "El servidor no tiene permiso para abrir el archivo."
        }
        "Give full control of the files to the account SQL Server runs as, on the server, and try again." => {
            "En el servidor, dale control total de los archivos a la cuenta con la que corre SQL Server y vuelve a intentarlo."
        }
        "It often happens after detaching a database: Windows leaves its files only to who detached it. On the server, in a command prompt (cmd) as administrator, give full control to the account SQL Server runs as and try again:" => {
            "Suele pasar después de separar una base: Windows deja sus archivos solo para quien la separó. En el servidor, en el símbolo del sistema (cmd) como administrador, dale control total a la cuenta con la que corre SQL Server y vuelve a intentarlo:"
        }
        "Another program has the file open." => "Otro programa tiene abierto el archivo.",
        "It may be another SQL Server instance that already has it attached, an antivirus or a backup of the disk. Close it on the server and try again." => {
            "Puede ser otra instancia de SQL Server que ya la tiene adjunta, un antivirus o una copia de seguridad del disco. Ciérralo en el servidor y vuelve a intentarlo."
        }
        "The server can't find a file." => "El servidor no encuentra un archivo.",
        "One of them isn't where the script says, or the account the server runs as can't see it." => {
            "Alguno no está donde dice el script, o la cuenta con la que corre el servidor no puede verlo."
        }
        "The database is from a newer SQL Server than this one." => {
            "La base de datos es de un SQL Server más nuevo que este."
        }
        "A database can't go back to an earlier version. Attach it on a server of its version or a later one." => {
            "Una base de datos no puede volver a una versión anterior. Adjúntala en un servidor de su versión o de una posterior."
        }
        "There is already a database with that name on the server." => {
            "Ya hay una base de datos con ese nombre en el servidor."
        }
        "Type another name to attach it as." => "Escribe otro nombre para adjuntarla.",
        // Giving back what a database's files don't use.
        "Shrink…" => "Reducir…",
        "Shrink logs…" => "Reducir registros…",
        "Shrink “{name}”" => "Reducir “{name}”",
        "Shrink logs" => "Reducir registros",
        "Its log" => "Su registro",
        "The database" => "La base de datos",
        "It takes" => "Ocupa",
        "In use" => "En uso",
        "Free" => "Libre",
        "Leave it at (MB)" => "Dejarlo en (MB)",
        "To give back" => "A devolver",
        "Recovery" => "Recuperación",
        "Reading how much its files take…" => "Leyendo cuánto ocupan sus archivos…",
        "Reading how much the files take now…" => "Leyendo cuánto ocupan ahora los archivos…",
        "How much the files take now couldn't be read: what came of it isn't known." => {
            "No se pudo leer cuánto ocupan ahora los archivos: no se sabe qué se logró."
        }
        "the sizes of its files" => "el tamaño de sus archivos",
        "It takes being db_owner of the database, or sysadmin." => {
            "Hace falta ser db_owner de la base de datos, o sysadmin."
        }
        "“{file}”: type a whole number of MB." => "“{file}”: escribe un número entero de MB.",
        "“{file}”: type a size smaller than it has now." => {
            "“{file}”: escribe un tamaño menor que el que tiene ahora."
        }
        "“{file}” can't be left at less than {least} MB: what is in use and some room." => {
            "“{file}” no puede quedar en menos de {least} MB: lo que está en uso y algo de margen."
        }
        "With these sizes there is nothing to give back." => {
            "Con estos tamaños no hay nada que devolver."
        }
        "There is no file to shrink." => "No hay ningún archivo que reducir.",
        "That size is less than what the file has in use and some room." => {
            "Ese tamaño es menor que lo que el archivo tiene en uso y algo de margen."
        }
        "Its log waits for a backup of it: until then it keeps everything." => {
            "Su registro espera una copia de seguridad del registro: hasta entonces lo guarda todo."
        }
        "Back it up and shrink again. It may take doing both twice." => {
            "Haz esa copia y vuelve a reducirlo. Puede que haya que hacer las dos cosas dos veces."
        }
        "Someone's transaction is open, and the log keeps all that came after it began." => {
            "Alguien tiene una transacción abierta, y el registro guarda todo lo que vino desde que empezó."
        }
        "It has to end, or be undone, before shrinking." => {
            "Tiene que terminar, o deshacerse, antes de reducir."
        }
        "A backup or a restore is running, which needs the log." => {
            "Hay una copia de seguridad o una restauración en marcha, que necesita el registro."
        }
        "Wait until it ends." => "Espera a que termine.",
        "Replication or change data capture hasn't read the log yet." => {
            "La replicación o la captura de datos modificados todavía no leyó el registro."
        }
        "Check that its log reader, or its capture job, is running." => {
            "Comprueba que esté en marcha su lector del registro, o su trabajo de captura."
        }
        "A replica or its mirror is behind, and the log keeps what it lacks." => {
            "Una réplica o su espejo está atrasado, y el registro guarda lo que le falta."
        }
        "Check that it is connected and catching up." => {
            "Comprueba que esté conectado y poniéndose al día."
        }
        "The server is about to let go of part of the log." => {
            "El servidor está por soltar una parte del registro."
        }
        "Try again in a moment." => "Vuelve a intentarlo en un momento.",
        "The server keeps the log for another reason: {reason}." => {
            "El servidor guarda el registro por otro motivo: {reason}."
        }
        "Look it up as log_reuse_wait_desc." => "Búscalo como log_reuse_wait_desc.",
        "The server only cuts whole parts of the log, and the one left crosses that size or is in use. A smaller size, or trying again later, may take it further." => {
            "El servidor solo recorta partes enteras del registro, y la que queda cruza ese tamaño o está en uso. Un tamaño menor, o volver a intentarlo más tarde, puede reducirlo más."
        }
        "Since {since}, session {session}: {who}." => "Desde {since}, sesión {session}: {who}.",
        "Back up its log…" => "Hacer copia del registro…",
        "Who needs its log couldn't be read, so changing it to SIMPLE recovery isn't offered." => {
            "No se pudo leer quién necesita su registro, así que no se ofrece pasarla a recuperación SIMPLE."
        }
        "It is in an availability group, which needs its log: it can't change to SIMPLE recovery." => {
            "Está en un grupo de disponibilidad, que necesita su registro: no puede pasar a recuperación SIMPLE."
        }
        "It is mirrored, which needs its log: it can't change to SIMPLE recovery." => {
            "Tiene un espejo, que necesita su registro: no puede pasar a recuperación SIMPLE."
        }
        "Its log is shipped to another server, whose copy would stop: changing to SIMPLE recovery isn't offered." => {
            "Su registro se envía a otro servidor, cuya copia se detendría: no se ofrece pasarla a recuperación SIMPLE."
        }
        "Its log empties by itself and stops being backed up. What is lost: the database can't be restored to a moment in time any more, only to its last full or differential backup." => {
            "Su registro se vacía solo y deja de tener copias de seguridad. Lo que se pierde: la base ya no se puede restaurar a un momento exacto, solo a su última copia completa o diferencial."
        }
        "Its log was backed up on {at}. Whatever makes those backups will fail from now on." => {
            "Su registro tuvo una copia de seguridad el {at}. Lo que haga esas copias fallará desde ahora."
        }
        "This server has no backups of its log." => {
            "Este servidor no tiene copias de seguridad de su registro."
        }
        "This login can't see whether its log is backed up. Ask before changing it." => {
            "Este inicio de sesión no puede ver si su registro tiene copias de seguridad. Pregunta antes de cambiarla."
        }
        "This login can't see whether its log is shipped to another server, whose copy would stop: changing to SIMPLE recovery isn't offered." => {
            "Este inicio de sesión no puede ver si su registro se envía a otro servidor, cuya copia se detendría: no se ofrece pasarla a recuperación SIMPLE."
        }
        "It has replication or change data capture. They go on, and keep the log until they read it." => {
            "Tiene replicación o captura de datos modificados. Siguen funcionando, y el registro se guarda hasta que lo leen."
        }
        "Change it to SIMPLE recovery first" => "Pasarla antes a recuperación SIMPLE",
        "Only the free end" => "Solo lo libre del final",
        "Move data to free more" => "Mover datos para liberar más",
        "Gives back what is free at the end of each file, at once and without moving anything." => {
            "Devuelve lo que está libre al final de cada archivo, al momento y sin mover nada."
        }
        "Moves what is at the end of each file to the gaps before it. It is slow, writes a lot in the log and leaves the indexes out of order, which makes queries slower. A file that will grow again isn't worth it." => {
            "Mueve lo que está al final de cada archivo a los huecos de antes. Es lento, escribe mucho en el registro y deja los índices desordenados, con lo que las consultas van más lentas. Si el archivo va a volver a crecer, no vale la pena."
        }
        "Rebuild its indexes after" => "Reconstruir sus índices después",
        "Puts them in order again, table by table. It needs room, and the file may grow with it." => {
            "Los vuelve a ordenar, tabla por tabla. Necesita espacio, y el archivo puede crecer con ello."
        }
        "The server moved what it could. Running it again may move more." => {
            "El servidor movió lo que pudo. Si se ejecuta otra vez puede que mueva más."
        }
        "There was nothing free at the end of the file. To give back more, data has to be moved." => {
            "No había nada libre al final del archivo. Para devolver más hay que mover datos."
        }
        "What was already given back stays, and no data is lost by stopping." => {
            "Lo que ya se devolvió queda así, y al detenerlo no se pierde ningún dato."
        }
        "It is in SIMPLE recovery now, and its log empty. Run it again to shrink it." => {
            "Ya está en recuperación SIMPLE, con el registro vacío. Ejecútalo otra vez para reducirlo."
        }
        "It is in SIMPLE recovery now." => "Ya está en recuperación SIMPLE.",
        "Its recovery model didn't change." => "Su modelo de recuperación no cambió.",
        "Its log has several files, or this login can't see them: shrink it from its own menu." => {
            "Su registro tiene varios archivos, o este inicio de sesión no puede verlos: redúcelo desde su propio menú."
        }
        "Choose at least one database." => "Elige al menos una base de datos.",
        "The ones already shrunk stay so, and no data is lost by stopping. The rest stay as they were." => {
            "Los que ya se redujeron quedan así, y al detenerlo no se pierde ningún dato. Los demás siguen como estaban."
        }
        "The logs with most to give back first. The size proposed for each leaves it room to work without growing again at once." => {
            "Primero, los registros con más para devolver. El tamaño propuesto para cada uno le deja margen para trabajar sin volver a crecer enseguida."
        }
        "Reading the server's logs…" => "Leyendo los registros del servidor…",
        "This login can't see any database whose log could be shrunk." => {
            "Este inicio de sesión no ve ninguna base de datos cuyo registro se pueda reducir."
        }
        "This login can't see the whole server: only the databases it can enter are here." => {
            "Este inicio de sesión no puede ver todo el servidor: aquí solo están las bases de datos en las que puede entrar."
        }
        "Line {line}: in SIMPLE recovery the log isn't backed up, and the database can't be restored to a moment in time" => {
            "Línea {line}: con recuperación SIMPLE el registro no tiene copias de seguridad, y la base no se puede restaurar a un momento exacto"
        }
        // Execution plans: what the buttons and the tab say.
        "Plan" => "Plan",
        "Execution plan" => "Plan de ejecución",
        "Estimated plan" => "Plan estimado",
        "Run with its plan" => "Ejecutar con plan",
        "Work out the steps without running anything ({shortcut})" => {
            "Calcula los pasos sin ejecutar nada ({shortcut})"
        }
        "Run the script for real and measure each step ({shortcut})" => {
            "Ejecuta el script de verdad y mide cada paso ({shortcut})"
        }
        "It runs nothing" => "No ejecuta nada",
        "It runs the script for real" => "Ejecuta el script de verdad",
        "Cost {cost}" => "Costo {cost}",
        "Explain with the assistant" => "Explicar con el asistente",
        "This plan carries no values of the script." => "Este plan no lleva valores del script.",
        "Values this plan carries" => "Valores que lleva este plan",
        "Send this plan to the assistant?" => "¿Enviar este plan al asistente?",
        "It goes to your model's provider: the steps, their costs and rows, the names of tables and columns, and the values written in the script." => {
            "Va al proveedor de tu modelo: los pasos, sus costos y filas, los nombres de tablas y columnas, y los valores escritos en el script."
        }
        "It ran: the values its parameters ran with go too, and may come from your data." => {
            "Se ejecutó: van también los valores con los que se ejecutaron sus parámetros, que pueden venir de tus datos."
        }
        "It carries no rows of your tables. The assistant runs nothing." => {
            "No lleva filas de tus tablas. El asistente no ejecuta nada."
        }
        "Send and explain" => "Enviar y explicar",
        "Explain this plan and tell me what I can improve." => {
            "Explica este plan y dime qué puedo mejorar."
        }
        "It can read this plan." => "Puede leer este plan.",
        "Running with its plan…" => "Ejecutando con plan…",
        "The script is running for real. The plan shows when it ends; if you stop it, there is no plan." => {
            "El script se está ejecutando de verdad. El plan aparece cuando termina; si lo detienes, no hay plan."
        }
        "Working out the plan…" => "Calculando el plan…",
        "The script isn't running." => "El script no se está ejecutando.",
        "Your login can't see plans in {database}" => {
            "Tu inicio de sesión no puede ver planes en {database}"
        }
        "{login} lacks the SHOWPLAN permission, which the server asks for both plans. Nothing ran. Run, without a plan, works as always." => {
            "A {login} le falta el permiso SHOWPLAN, y el servidor lo pide para los dos planes. No se ejecutó nada. Ejecutar, sin plan, funciona igual que siempre."
        }
        "What who manages the server can run" => {
            "Lo que puede ejecutar quien administra el servidor"
        }
        "Copy script" => "Copiar script",
        "No plan yet" => "Sin plan todavía",
        "The plan shows how SQL Server solves the query, step by step, and where the cost is." => {
            "El plan muestra cómo resuelve SQL Server la consulta, paso por paso, y dónde está el costo."
        }
        "Works out the steps and their cost. It runs nothing." => {
            "Calcula los pasos y su costo. No ejecuta nada."
        }
        "Runs the script for real and measures the rows and the time of each step." => {
            "Ejecuta el script de verdad y mide las filas y el tiempo de cada paso."
        }
        "None of the script's statements has a plan." => {
            "Ninguna instrucción del script tiene plan."
        }
        "The plan is too large to show." => "El plan es demasiado grande para mostrarlo.",
        "The plan the server sent can't be read." => {
            "No se puede leer el plan que envió el servidor."
        }
        "The server didn't answer with a plan, so nothing of the script was sent." => {
            "El servidor no respondió con un plan, así que no se envió nada del script."
        }
        "This query's session doesn't answer with rows, as with SET NOEXEC, PARSEONLY or SHOWPLAN_XML ON, so its plan wasn't asked for. Nothing was sent, and the session stays as it was." => {
            "La sesión de esta consulta no responde con filas, como con SET NOEXEC, PARSEONLY o SHOWPLAN_XML ON, así que no se pidió su plan. No se envió nada y la sesión sigue como estaba."
        }
        "The plan left this query on the database “{now}”, and it was on “{before}”." => {
            "El plan dejó esta consulta en la base de datos “{now}”, y estaba en “{before}”."
        }
        "The app closed it: the server went on answering with plans, or with nothing, instead of with rows." => {
            "La cerró la app: el servidor seguía respondiendo con planes, o con nada, en lugar de filas."
        }
        "Statement {at} of {count}" => "Instrucción {at} de {count}",
        "{share} of the script" => "{share} del script",
        "Previous statement" => "Instrucción anterior",
        "Next statement" => "Instrucción siguiente",
        "The script had more plans than what is kept." => {
            "El script tenía más planes de los que se guardan."
        }
        "The estimate failed." => "La previsión falló.",
        "Update statistics…" => "Actualizar estadísticas…",
        "Take UPDATE STATISTICS to a new query. It runs nothing." => {
            "Lleva UPDATE STATISTICS a una consulta nueva. No ejecuta nada."
        }
        "It is in a new query. Nothing ran." => "Está en una consulta nueva. No se ejecutó nada.",
        "Costliest path" => "Ruta más costosa",
        "Thicker, more rows" => "Más gruesa, más filas",
        "← It is read from right to left" => "← Se lee de derecha a izquierda",
        "Zoom to 100 % (⇧0)" => "Zoom al 100 % (⇧0)",
        "Fit it in view (⇧1)" => "Ajustar a la vista (⇧1)",
        "The costliest" => "Lo más costoso",
        "expected" => "previstas",
        "{count} expected" => "previstas {count}",
        "Close the details" => "Cerrar los detalles",
        "Suggested index" => "Índice sugerido",
        "{share} less cost, by SQL Server's estimate" => "{share} menos de costo, según SQL Server",
        "See script" => "Ver script",
        "Hide script" => "Ocultar script",
        "Take it to the editor" => "Llevar al editor",
        "It takes up space, and each write to the table takes a little longer." => {
            "Ocupa espacio, y cada escritura en la tabla tarda algo más."
        }
        "Creating it can block the table while it lasts." => {
            "Crearlo puede bloquear la tabla mientras dura."
        }
        "Expected" => "Previsto",
        "Actual" => "Real",
        "Estimated · nothing ran" => "Estimado · no se ejecutó nada",
        "Rows out" => "Filas que salen",
        "Rows expected" => "Filas previstas",
        "Rows it read" => "Filas que leyó",
        "Rows it would read" => "Filas que leería",
        "Own time" => "Tiempo propio",
        "Own cost" => "Costo propio",
        "Disk + processor" => "Disco + procesador",
        "Times it was expected to run" => "Veces que se previó ejecutarlo",
        "Accumulated cost" => "Costo acumulado",
        "Index" => "Índice",
        // Its sentences.
        "{share} of the cost is in {step}" => "El {share} del costo está en {step}",
        "reading the whole of {table}" => "recorrer {table} entera",
        "seeking in {table}" => "buscar en {table}",
        "fetching the rest of each row of {table}" => "traer el resto de cada fila de {table}",
        "writing in {table}" => "escribir en {table}",
        "joining rows" => "unir filas",
        "grouping rows" => "agrupar filas",
        "sorting rows" => "ordenar filas",
        "the step “{step}”" => "el paso “{step}”",
        "It wrote {kept} rows." => "Escribió {kept} filas.",
        "It writes about {kept} rows." => "Escribe unas {kept} filas.",
        "It read its {read} rows to keep {kept}." => {
            "Leyó sus {read} filas para quedarse con {kept}."
        }
        "It reads its {read} rows to keep about {kept}." => {
            "Lee sus {read} filas para quedarse con unas {kept}."
        }
        "{kept} rows came out of it." => "Salieron {kept} filas.",
        "About {kept} rows come out of it." => "Salen unas {kept} filas.",
        "It took {own} of the {all}." => "Tardó {own} de los {all}.",
        "There is no index by {columns}." => "No hay un índice por {columns}.",
        "In “{step}”, {expected} rows were expected and {rows} came." => {
            "En “{step}” se esperaban {expected} filas y llegaron {rows}."
        }
        "“{step}” ran out of memory and wrote to tempdb." => {
            "“{step}” se quedó sin memoria y escribió en tempdb."
        }
        "It ran out of memory and wrote to tempdb." => "Se quedó sin memoria y escribió en tempdb.",
        "It wrote {size} KB." => "Escribió {size} KB.",
        "It had {size} KB of memory." => "Tenía {size} KB de memoria.",
        "It joins every row of one side with every row of the other: no condition relates them." => {
            "Une cada fila de un lado con todas las del otro: ninguna condición los relaciona."
        }
        "It converts a type, and so it can't seek in an index: {expression}" => {
            "Convierte un tipo, y por eso no puede buscar en un índice: {expression}"
        }
        "It converts a type, which spoils the estimates: {expression}" => {
            "Convierte un tipo, y eso estropea las previsiones: {expression}"
        }
        "There are no statistics of {columns}: its rows are a guess." => {
            "No hay estadísticas de {columns}: sus filas son una suposición."
        }
        "It was given {granted} KB of memory and used {used} KB." => {
            "Se le dieron {granted} KB de memoria y usó {used} KB."
        }
        "SQL Server warns: {name}" => "SQL Server avisa: {name}",
        "{count} times more rows came than expected." => {
            "Llegaron {count} veces más filas de las previstas."
        }
        "The statistics of {table} are from {date}." => {
            "Las estadísticas de {table} son del {date}."
        }
        // What an operator does with its rows.
        "Columns out" => "Columnas que salen",
        "Seeks by" => "Busca por",
        "Filters after reading" => "Filtra después de leer",
        "Keeps only" => "Se queda solo con",
        "Joins on" => "Une por",
        "Also compares" => "También compara",
        "Groups by" => "Agrupa por",
        "Sorts by" => "Ordena por",
        "Sets" => "Cambia",
        // The operators, and what each does.
        "Reads it whole, row by row, and drops the rows that don't match." => {
            "Lo lee entero, fila por fila, y descarta las filas que no cumplen."
        }
        "Reads it whole. All of its rows are needed here." => {
            "Lo lee entero. Aquí hacen falta todas sus filas."
        }
        "Result" => "Resultado",
        "Hands the rows to the query." => "Entrega las filas a la consulta.",
        "Says how many rows changed." => "Informa cuántas filas cambiaron.",
        "Builds a table in memory with one side and looks up in it each row of the other." => {
            "Arma una tabla en memoria con un lado y busca en ella cada fila del otro."
        }
        "For each row of one side, looks for its matches on the other." => {
            "Por cada fila de un lado, busca las que le corresponden en el otro."
        }
        "Goes through both sides at once: they come in the same order." => {
            "Recorre los dos lados a la vez: vienen en el mismo orden."
        }
        "Lets each row through when the other side has at least one match." => {
            "Deja pasar cada fila que tenga al menos una correspondencia en el otro lado."
        }
        "Lets each row through when the other side has no match." => {
            "Deja pasar cada fila que no tenga ninguna correspondencia en el otro lado."
        }
        "Scan the clustered index" => "Recorrer el índice agrupado",
        "Scan the index" => "Recorrer el índice",
        "Scan the columnstore index" => "Recorrer el índice por columnas",
        "Scan the table" => "Recorrer la tabla",
        "Seek in the clustered index" => "Buscar en el índice agrupado",
        "Seek in the index" => "Buscar en el índice",
        "Goes straight to the rows it needs, without reading the others." => {
            "Va directo a las filas que necesita, sin leer las demás."
        }
        "Look up the rest of the row" => "Buscar el resto de la fila",
        "The index lacks some column: fetches it from the table, row by row." => {
            "Al índice le falta alguna columna: la trae de la tabla, fila por fila."
        }
        "Group with a hash table" => "Agrupar con tabla hash",
        "Gathers each group's rows in memory and works out its totals." => {
            "Junta en memoria las filas de cada grupo y calcula sus totales."
        }
        "Group a part with a hash table" => "Agrupar una parte con tabla hash",
        "Each thread gathers its own rows; another step joins the totals." => {
            "Cada hilo junta sus propias filas; otro paso une los totales."
        }
        "Check that it exists" => "Comprobar que exista",
        "Check that it doesn't exist" => "Comprobar que no exista",
        "Remove duplicates" => "Quitar duplicados",
        "Keeps in memory the rows already seen and drops the repeated ones." => {
            "Guarda en memoria las filas ya vistas y descarta las repetidas."
        }
        "Join with a hash table" => "Unir con tabla hash",
        "Join row by row" => "Unir fila por fila",
        "Join two sorted sides" => "Unir dos lados ordenados",
        "Join, choosing how as it runs" => "Unir, eligiendo cómo sobre la marcha",
        "Picks a hash table or row by row once it sees how many rows come." => {
            "Elige entre tabla hash y fila por fila cuando ve cuántas filas llegan."
        }
        "Group rows already sorted" => "Agrupar filas ya ordenadas",
        "Works out each group's totals as its rows go by." => {
            "Calcula los totales de cada grupo a medida que pasan sus filas."
        }
        "Work out a window function" => "Calcular una función de ventana",
        "Works out totals or positions over each group without joining its rows." => {
            "Calcula totales o posiciones en cada grupo sin juntar sus filas."
        }
        "Sort and keep the first ones" => "Ordenar y quedarse con las primeras",
        "Sorts the rows and keeps only the first ones." => {
            "Ordena las filas y se queda solo con las primeras."
        }
        "Sort and remove duplicates" => "Ordenar y quitar duplicados",
        "Sorts the rows and keeps one of each." => "Ordena las filas y se queda con una de cada.",
        "Sort the rows" => "Ordenar las filas",
        "Waits for every row and sorts them in memory." => {
            "Espera todas las filas y las ordena en memoria."
        }
        "Keep the first ones" => "Quedarse con las primeras",
        "Stops once it has the rows that were asked for." => {
            "Se detiene cuando tiene las filas que se pidieron."
        }
        "Filter the rows" => "Filtrar las filas",
        "Drops the rows that don't match." => "Descarta las filas que no cumplen.",
        "Work out a value" => "Calcular un valor",
        "Adds to each row a value worked out from its columns." => {
            "Agrega a cada fila un valor calculado con sus columnas."
        }
        "Put the rows together" => "Juntar las filas",
        "Hands over the rows of each side, one after the other." => {
            "Entrega las filas de cada lado, una tras otra."
        }
        "Values of the script itself" => "Valores del propio script",
        "Makes rows without reading any table." => "Crea filas sin leer ninguna tabla.",
        "Split into groups" => "Separar en grupos",
        "Marks where each group of rows begins." => "Marca dónde empieza cada grupo de filas.",
        "Number the rows" => "Numerar las filas",
        "Gives each row its number or position." => "Le da a cada fila su número o posición.",
        "Gather the threads" => "Reunir los hilos",
        "Puts together the rows of several threads." => "Junta las filas de varios hilos.",
        "Hand out to the threads" => "Repartir entre los hilos",
        "Hands out the rows among several threads." => "Reparte las filas entre varios hilos.",
        "Hand out again among the threads" => "Volver a repartir entre los hilos",
        "Moves each row to the thread that has to work on it." => {
            "Lleva cada fila al hilo que tiene que trabajarla."
        }
        "Filter in advance" => "Filtrar por adelantado",
        "Notes which values have a match, to drop the others sooner." => {
            "Anota qué valores tienen correspondencia, para descartar antes los demás."
        }
        "Keep a copy for later" => "Guardar una copia para después",
        "Keeps the rows in tempdb to use them again." => {
            "Guarda las filas en tempdb para volver a usarlas."
        }
        "Build a temporary index" => "Armar un índice temporal",
        "Keeps the rows in tempdb with an index, only for this query." => {
            "Guarda las filas en tempdb con un índice, solo para esta consulta."
        }
        "Keep how many there are" => "Guardar cuántas hay",
        "Remembers how many rows there were, not the rows." => {
            "Recuerda cuántas filas hubo, no las filas."
        }
        "Read a function" => "Leer una función",
        "Takes the rows a function returns." => "Toma las filas que devuelve una función.",
        "Ask another server" => "Consultar a otro servidor",
        "Runs a part of the query on a linked server." => {
            "Ejecuta una parte de la consulta en un servidor vinculado."
        }
        "Insert into the clustered index" => "Insertar en el índice agrupado",
        "Insert into the index" => "Insertar en el índice",
        "Insert into the table" => "Insertar en la tabla",
        "Writes each new row." => "Escribe cada fila nueva.",
        "Writes each new row in the index." => "Escribe cada fila nueva en el índice.",
        "Update the clustered index" => "Actualizar el índice agrupado",
        "Update the index" => "Actualizar el índice",
        "Update the table" => "Actualizar la tabla",
        "Writes the new values in each row." => "Escribe los valores nuevos en cada fila.",
        "Writes the new values in the index." => "Escribe los valores nuevos en el índice.",
        "Delete from the clustered index" => "Eliminar del índice agrupado",
        "Delete from the index" => "Eliminar del índice",
        "Delete from the table" => "Eliminar de la tabla",
        "Deletes each row." => "Elimina cada fila.",
        "Deletes each row from the index." => "Elimina cada fila del índice.",
        "Merge into the clustered index" => "Combinar en el índice agrupado",
        "Merge into the table" => "Combinar en la tabla",
        "Inserts, updates or deletes each row as it matches." => {
            "Inserta, actualiza o elimina cada fila según corresponda."
        }
        "Show the results ({shortcut})" => "Mostrar los resultados ({shortcut})",
        "Hide the results ({shortcut})" => "Ocultar los resultados ({shortcut})",
        "Grid" => "Grilla",
        "Row count" => "Cantidad de filas",
        "Sum" => "Suma",
        "Average" => "Promedio",
        "Minimum" => "Mínimo",
        "Maximum" => "Máximo",
        "Number of values" => "Cantidad de valores",
        "{list} and {last}" => "{list} y {last}",
        "{aggregate} of {columns} by {x}" => "{aggregate} de {columns} por {x}",
        "{columns} by {x}" => "{columns} por {x}",
        "{count} values of {x}" => "{count} valores de {x}",
        "The {shown} largest of {count}" => "Los {shown} mayores de {count}",
        "the others add up to {value}" => "los demás suman {value}",
        "the others average {value}" => "los demás promedian {value}",
        "the least of the others is {value}" => "el mínimo de los demás es {value}",
        "the most of the others is {value}" => "el máximo de los demás es {value}",
        "See them all" => "Ver todos",
        "See the {count} largest" => "Ver los {count} mayores",
        "Only with the first {shown} of {total} rows: the totals can be larger" => {
            "Solo con las primeras {shown} de {total} filas: los totales pueden ser mayores"
        }
        "Only with the first {shown} of {total} rows: the values can change" => {
            "Solo con las primeras {shown} de {total} filas: los valores pueden cambiar"
        }
        "With the filter: {shown} of {count} rows" => "Con el filtro: {shown} de {count} filas",
        "With the changes to the rows that aren't written yet" => {
            "Con los cambios a las filas que aún no se escriben"
        }
        "{y} can hardly be seen at this scale: chart it alone" => {
            "{y} casi no se ve en esta escala: grafícala sola"
        }
        "{count} row without {x} isn't drawn" => "{count} fila sin {x} no se dibuja",
        "{count} rows without {x} aren't drawn" => "{count} filas sin {x} no se dibujan",
        "no value" => "sin valor",
        "The image has only the first ones" => "La imagen solo tiene los primeros",
        "Image copied" => "Imagen copiada",
        "The image couldn't be made: {error}" => "No se pudo hacer la imagen: {error}",
        "Copy image" => "Copiar imagen",
        "Save image…" => "Guardar imagen…",
        "Bars" => "Barras",
        "Horizontal bars" => "Horizontales",
        "Lines" => "Líneas",
        "X axis" => "Eje X",
        "Y axis" => "Eje Y",
        "{x} repeats:" => "{x} se repite:",
        "Automatic" => "Automático",
        "Go back to what the app picks by itself" => "Volver a lo que la app elige sola",
        "Working out the chart…" => "Calculando el gráfico…",
        "There are no rows to chart." => "No hay filas para graficar.",
        "This result has no numeric columns" => "Este resultado no tiene columnas numéricas",
        "A chart needs one for the Y axis. You can also count how many rows there are of each value." => {
            "Un gráfico necesita una para el eje Y. También puedes contar cuántas filas hay de cada valor."
        }
        "Count rows by {x}" => "Contar filas por {x}",
        "Back to the grid" => "Volver a la grilla",
        "{title}. {count} values. The arrows read them one by one." => {
            "{title}. {count} valores. Con las flechas se leen uno por uno."
        }
        // A database's page.
        "Properties · {database}" => "Propiedades · {database}",
        "{server} · read on {when}" => "{server} · leída el {when}",
        "The database's properties couldn't be read." => {
            "No se pudieron leer las propiedades de la base de datos."
        }
        "The server doesn't show this database: it may be gone or have another name, or this login may not see it." => {
            "El servidor no muestra esta base de datos: puede que ya no esté, que tenga otro nombre o que este inicio de sesión no la vea."
        }
        "The server's answer isn't one this app knows." => {
            "Esta app no conoce la respuesta del servidor."
        }
        "Reading…" => "Leyendo…",
        "This part couldn't be read" => "No se pudo leer esta parte",
        "This login needs {permission}." => "Este inicio de sesión necesita {permission}.",
        "not known" => "no se sabe",
        "Offline" => "Fuera de línea",
        "Restoring" => "Restaurando",
        "Recovering" => "Recuperando",
        "Recovery pending" => "Recuperación pendiente",
        "Suspect" => "Sospechosa",
        "Emergency" => "Emergencia",
        // Its sizes, dates and ages.
        "{count} min" => "{count} min",
        "{count} hour" => "{count} hora",
        "{count} hours" => "{count} horas",
        "{amount} ago" => "hace {amount}",
        "today, {time}" => "hoy, {time}",
        // Its files.
        "Space" => "Espacio",
        "{size} in {count} file, {free} free inside" => {
            "{size} en {count} archivo, {free} libres dentro"
        }
        "{size} in {count} files, {free} free inside" => {
            "{size} en {count} archivos, {free} libres dentro"
        }
        "{size} in {count} file" => "{size} en {count} archivo",
        "{size} in {count} files" => "{size} en {count} archivos",
        "Free inside" => "Libre dentro",
        "Free in the disk" => "Libre en el disco",
        "Grows by" => "Crece de a",
        "{used} of {size}" => "{used} de {size}",
        "of {size} in {disk}" => "de {size} en {disk}",
        "Nearly full:" => "Casi lleno:",
        "Other" => "Otro",
        "no longer grows" => "ya no crece",
        "doesn't grow" => "no crece",
        "fixed size" => "tamaño fijo",
        "limit of {size}" => "límite de {size}",
        "up to {size}" => "hasta {size}",
        "without a limit" => "sin límite",
        "{size} don't fit in the disk" => "no caben {size} en el disco",
        "Its files can't be seen" => "No se pueden ver sus archivos",
        "Its files can't be seen while it isn't open" => {
            "No se pueden ver sus archivos mientras no está abierta"
        }
        "To see the room in the disks, this login needs {permission}." => {
            "Para ver el espacio de los discos, este inicio de sesión necesita {permission}."
        }
        // Its backups.
        "Backups" => "Copias de seguridad",
        "It can be recovered up to {when}" => "Se puede recuperar hasta: {when}",
        "{ago}, if the files of its backups are well" => {
            "{ago}, si los archivos de sus copias están bien"
        }
        "By the server's history of backups" => "Según el historial de copias del servidor",
        "{amount} of changes would be lost today" => "Hoy se perderían {amount} de cambios",
        "It can only be recovered up to {when}" => "Solo se puede recuperar hasta: {when}",
        "It was never backed up" => "Nunca se hizo una copia",
        "By this server's history" => "Según el historial de este servidor",
        "Copy only" => "Solo copia",
        "never" => "nunca",
        "no backup" => "ninguna",
        "since the last full one" => "desde la última completa",
        "nothing could bring it back" => "nada podría recuperarla",
        "with simple recovery there aren't any" => "con recuperación simple no hay",
        "its recovery model needs them" => "su modelo de recuperación las necesita",
        "Back it up…" => "Hacer copia de seguridad…",
        "To be backed up it has to be online." => "Para copiarla tiene que estar en línea.",
        "This kind of database isn't backed up." => {
            "De este tipo de base de datos no se hacen copias."
        }
        "It can't be known whether it has backups" => "No se puede saber si tiene copias",
        "The service makes its backups by itself" => "El servicio hace sus copias por su cuenta",
        "This server keeps no history of them to read." => {
            "Este servidor no guarda un historial de ellas que se pueda leer."
        }
        // Its facts.
        "General facts" => "Datos generales",
        "State" => "Estado",
        "Compatibility" => "Compatibilidad",
        "Owner" => "Propietario",
        "Created" => "Creada",
        // Its tables.
        "Largest tables" => "Tablas más grandes",
        "{first} takes {percent} % of what is in use" => {
            "{first} ocupa el {percent} % de lo que está en uso"
        }
        "{first} and {second} take {percent} % of what is in use" => {
            "{first} y {second} ocupan el {percent} % de lo que está en uso"
        }
        "It has no tables" => "No tiene tablas",
        "Rows" => "Filas",
        "Total" => "Total",
        "Part of the database" => "Parte de la base",
        "Show it in the explorer" => "Mostrarla en el explorador",
        "{count} other table" => "Otra tabla",
        "{count} other tables" => "Otras {count} tablas",
        "The server's own and set aside" => "Del servidor y apartado",
        "The server's own, and tables this login can't see" => {
            "Del servidor, y tablas que este inicio de sesión no ve"
        }
        "Its tables can't be seen" => "No se pueden ver sus tablas",
        "This login can't open {name}." => "Este inicio de sesión no puede abrir {name}.",
        "Its tables can't be read while it isn't online" => {
            "Sus tablas no se pueden leer mientras no está en línea"
        }
        "Once it is, here is what each one takes." => {
            "Cuando lo esté, aquí se ve cuánto ocupa cada una."
        }
        "It can't be seen what its tables take" => "No se puede ver cuánto ocupan sus tablas",
        // What needs attention in it.
        "Full backup…" => "Copia completa…",
        "Log backup…" => "Copia del registro…",
        "See the activity" => "Ver la actividad",
        "{name} is offline" => "{name} está fuera de línea",
        "Nobody can use it. Its files are still on the server; here is what can be known without opening it." => {
            "Nadie puede usarla. Sus archivos siguen en el servidor; aquí se ve lo que se puede saber sin abrirla."
        }
        "{name} isn't online: {state}" => "{name} no está en línea: {state}",
        "A backup is being restored in it, or more are expected. Until that ends nobody can use it." => {
            "Se está restaurando una copia en ella, o se esperan más. Hasta que termine nadie puede usarla."
        }
        "The server is getting it ready. It opens by itself when it ends." => {
            "El servidor la está preparando. Se abre sola cuando termina."
        }
        "The server couldn't start to open it: a file or memory is missing. Its error log says why." => {
            "El servidor no pudo empezar a abrirla: falta un archivo o memoria. Su registro de errores dice por qué."
        }
        "The server couldn't open it and it may be damaged. Its error log says why." => {
            "El servidor no pudo abrirla y puede estar dañada. Su registro de errores dice por qué."
        }
        "Only an administrator can read it, to repair it." => {
            "Solo un administrador puede leerla, para repararla."
        }
        "Nobody can use it as it is now." => "Nadie puede usarla como está ahora.",
        "The log is {percent} % full" => "El registro está lleno al {percent} %",
        "It can't pass {limit}: once full, the database stops taking changes. Only a log backup empties it, and there was never one." => {
            "No puede pasar de {limit}: cuando se llene, la base deja de aceptar cambios. Solo una copia del registro lo vacía, y nunca se hizo una."
        }
        "It can't pass {limit}: once full, the database stops taking changes. Only a log backup empties it." => {
            "No puede pasar de {limit}: cuando se llene, la base deja de aceptar cambios. Solo una copia del registro lo vacía."
        }
        "It can't pass {limit}: once full, the database stops taking changes. An open transaction keeps it from being emptied." => {
            "No puede pasar de {limit}: cuando se llene, la base deja de aceptar cambios. Una transacción abierta impide vaciarlo."
        }
        "It can't pass {limit}: once full, the database stops taking changes. Nothing keeps the server from reusing its room." => {
            "No puede pasar de {limit}: cuando se llene, la base deja de aceptar cambios. Nada impide que el servidor reutilice su espacio."
        }
        "It can't pass {limit}: once full, the database stops taking changes. The server says that it waits for {wait}." => {
            "No puede pasar de {limit}: cuando se llene, la base deja de aceptar cambios. El servidor dice que espera por {wait}."
        }
        "The file {files} is {percent} % full" => "El archivo {files} está lleno al {percent} %",
        "The files {files} are {percent} % full" => {
            "Los archivos {files} están llenos al {percent} %"
        }
        "It can't pass {limit}: once full, nothing more can be written in its tables. It takes a larger limit, room in the disk or another file." => {
            "No puede pasar de {limit}: cuando se llene, no se podrá escribir más en sus tablas. Hace falta un límite mayor, espacio en el disco u otro archivo."
        }
        "If the database were lost, everything in it would be. This server's history has no full backup of it." => {
            "Si se perdiera la base, se pierde todo. El historial de este servidor no tiene ninguna copia completa de ella."
        }
        "The last backup is {amount} old" => "La última copia tiene {amount}",
        "If the database were lost, everything written since {when} would be too." => {
            "Si se perdiera la base, se pierde todo lo escrito desde: {when}."
        }
        "To bring the database back it would take every log backup since {when}, and none can be missing." => {
            "Para recuperar la base harían falta todas las copias del registro desde {when}, sin que falte ninguna."
        }
        "Its log was never backed up" => "Nunca se hizo una copia de su registro",
        "The last log backup is {amount} old" => "La última copia del registro tiene {amount}",
        "With {recovery} recovery it needs them, and the server takes none until there is a full backup." => {
            "Con recuperación {recovery} hacen falta, y el servidor no acepta ninguna hasta que haya una copia completa."
        }
        "With {recovery} recovery it needs them: without them the log only grows, and what was written since the last backup can't be recovered." => {
            "Con recuperación {recovery} hacen falta: sin ellas el registro solo crece, y lo escrito desde la última copia no se puede recuperar."
        }
        "The disk {disk} is nearly full" => "El disco {disk} está casi lleno",
        "{free} are left of {total}. If it fills up, its files can't grow." => {
            "Quedan {free} de {total}. Si se llena, sus archivos no pueden crecer."
        }
        // The server's activity: how it is read.
        "The server's activity" => "Actividad del servidor",
        "Activity of {server}" => "Actividad de {server}",
        "Reading the server's activity…" => "Leyendo la actividad del servidor…",
        "Every {count} s" => "Cada {count} s",
        "Every {count} s, as the server is slow or fails" => {
            "Cada {count} s, porque el servidor tarda o falla"
        }
        "updated at {time}" => "actualizado a las {time}",
        "Paused" => "En pausa",
        "Paused while you decide" => "En pausa mientras confirmas",
        "Not being updated" => "Sin actualizar",
        "The server is taking long to answer…" => "El servidor está tardando en responder…",
        "The server's activity couldn't be read." => "No se pudo leer la actividad del servidor.",
        "The activity has no connection to the server. The queries keep their own." => {
            "La actividad no tiene conexión con el servidor. Las consultas conservan la suya."
        }
        // Who blocks whom.
        "Blocking" => "Bloqueos",
        "Blocks {count}" => "Bloquea a {count}",
        "1 session waits for another one." => "1 sesión espera por otra.",
        "{count} sessions wait for another one." => "{count} sesiones esperan por otra.",
        "{count} sessions wait for {others} others." => {
            "{count} sesiones esperan por otras {others}."
        }
        "The longest wait is {time}." => "La espera más larga lleva {time}.",
        "Nobody waits for another session." => "Nadie espera por otra sesión.",
        "If someone blocks, it shows here." => "Si alguien bloquea, aparece aquí.",
        "Waits for" => "Espera",
        "to read" => "para leer",
        "to change" => "para modificar",
        "for its structure" => "por su estructura",
        "an object without a name here" => "un objeto sin nombre aquí",
        "something the server doesn't name" => "algo que el servidor no nombra",
        "It is no longer in the list: it may have just left" => {
            "Ya no está en la lista: puede que acabe de irse"
        }
        "This login can't see it" => "Este inicio de sesión no la ve",
        "A distributed transaction that no session has any more" => {
            "Una transacción distribuida que ya no tiene ninguna sesión"
        }
        "A transaction that is undone when its database recovers" => {
            "Una transacción que se deshace cuando su base se recupere"
        }
        "The server can't say right now who it is" => "El servidor no puede decir ahora quién es",
        "They wait for each other. The server cuts one of them by itself in a few seconds." => {
            "Se esperan entre ellas. El servidor corta a una por su cuenta en unos segundos."
        }
        "You only see the sessions of your own login" => {
            "Solo ves las sesiones de tu propio inicio de sesión"
        }
        "{login} lacks the VIEW SERVER STATE permission. There may be blocking that doesn't show here." => {
            "A {login} le falta el permiso VIEW SERVER STATE. Puede haber bloqueos que aquí no aparecen."
        }
        "Whoever manages the server runs it. It lets this login see what everyone runs." => {
            "Lo ejecuta quien administra el servidor. Da acceso a ver lo que ejecutan todos."
        }
        // The sessions.
        "Active sessions" => "Sesiones activas",
        "Filter sessions" => "Filtrar sesiones",
        "Clear the filter" => "Borrar el filtro",
        "No session has “{text}”." => "Ninguna sesión contiene “{text}”.",
        "{shown} of {count}" => "{shown} de {count}",
        "{count} · running, waiting or with an open transaction, and this app's" => {
            "{count} · en ejecución, en espera o con una transacción abierta, y las de esta app"
        }
        "{count}, all of this app" => "{count}, todas de esta app",
        "{count}, all of your own login" => "{count}, todas de tu inicio de sesión",
        "Wait" => "Espera",
        "What it runs" => "Qué ejecuta",
        "Computer" => "Equipo",
        "Program" => "Programa",
        "For session {id}" => "A la sesión {id}",
        "For another transaction" => "A otra transacción",
        "Idle" => "Inactiva",
        "Idle, with an open transaction" => "Inactiva, con transacción abierta",
        "Running, with an open transaction" => "En ejecución, con transacción abierta",
        "Undoing" => "Deshaciendo",
        "Undoing its changes" => "Deshaciendo sus cambios",
        "Undoing its changes · {done} %" => "Deshaciendo sus cambios · {done} %",
        "This app" => "Esta app",
        "Explorer" => "Explorador",
        // One session.
        "Session {id}" => "Sesión {id}",
        "session {id}" => "la sesión {id}",
        "This session ended. Select another one to see its details." => {
            "Esta sesión ya terminó. Selecciona otra para ver sus detalles."
        }
        "It is this app's: it is stopped from its tab." => {
            "Es de esta app: se detiene desde su pestaña."
        }
        "It is this app's and isn't cut from here." => "Es de esta app y no se corta desde aquí.",
        "It is this app's and isn't cut from here. The object explorer uses it." => {
            "Es de esta app y no se corta desde aquí. La usa el explorador de objetos."
        }
        "It is this app's and isn't cut from here. It reads what you see on this page." => {
            "Es de esta app y no se corta desde aquí. Lee lo que ves en esta página."
        }
        "It is one of the server's own: it isn't cut." => {
            "Es una de las del propio servidor: no se corta."
        }
        "Go to {query}" => "Ir a {query}",
        "It has waited for {time}" => "Espera hace {time}",
        "It wants {object} {want}." => "Quiere {object} {want}.",
        "Who has it is" => "La tiene",
        "Transaction open for {time}" => "Transacción abierta hace {time}",
        "It has an open transaction" => "Tiene una transacción abierta",
        "It began at {time}." => "Empezó a las {time}.",
        "It has {size} of changes not committed." => "Lleva {size} de cambios sin confirmar.",
        "It holds {tables}." => "Retiene {tables}.",
        "It finished running and nobody committed or rolled back." => {
            "Terminó de ejecutar y nadie hizo COMMIT ni ROLLBACK."
        }
        "Without an open transaction." => "Sin transacción abierta.",
        "The last thing it ran" => "Lo último que ejecutó",
        "Open in a new query, without running it" => "Abrir en una consulta nueva, sin ejecutarla",
        "Session opened" => "Conectada",
        "for {time}" => "hace {time}",
        "since {time}" => "desde {time}",
        // Cutting one off.
        "Cut session…" => "Cortar sesión…",
        "Cut session {id} of {login}?" => "¿Cortar la sesión {id} de {login}?",
        "Cut session {id}" => "Cortar la sesión {id}",
        "database {name}" => "base de datos {name}",
        "{server} is marked as production" => "{server} está marcada como producción",
        "What it didn't commit is lost." => "Se pierde lo que no confirmó.",
        "{size} of changes are undone in {tables}." => "Se deshacen {size} de cambios en {tables}.",
        "{size} of changes are undone." => "Se deshacen {size} de cambios.",
        "Its changes in {tables} are undone." => "Se deshacen sus cambios en {tables}.",
        "Everything it did since it began its transaction is undone." => {
            "Se deshace todo lo que hizo desde que empezó su transacción."
        }
        "Undoing can take as long as doing it did." => {
            "Deshacer puede tardar tanto como tardó en hacerse."
        }
        "Until it ends it goes on blocking, and it can't be stopped." => {
            "Hasta que termine sigue bloqueando, y no se puede cancelar."
        }
        "It has no open transaction." => "No tiene una transacción abierta.",
        "If it is changing data, what that statement did is undone." => {
            "Si está modificando datos, se deshace lo de esa instrucción."
        }
        "Its connection closes." => "Se cierra su conexión.",
        "{login} will see an error in {program}." => "{login} verá un error en {program}.",
        "its program" => "su programa",
        "Then the session that waits can go on." => "Después puede seguir la sesión que espera.",
        "Then the {count} sessions that wait can go on." => {
            "Después pueden seguir las {count} sesiones que esperan."
        }
        "Cutting it off…" => "Cortándola…",
        "The server took the script, and the session is still there." => {
            "El servidor recibió el script, y la sesión todavía está."
        }
        "Cut off." => "Cortada.",
        "The server is undoing its changes." => "El servidor deshace sus cambios.",
        "The server is undoing its changes: {done} %." => {
            "El servidor deshace sus cambios: {done} %."
        }
        "Nothing was cut: session {id} was already gone, or its number is another one's now." => {
            "No se cortó nada: la sesión {id} ya no estaba, o su número es ahora de otra."
        }
        "the connection that showed the session was lost before." => {
            "antes se perdió la conexión que mostró la sesión."
        }
        "It wasn't cut: {error}" => "No se cortó: {error}",
        "Session {id} is no longer connected." => "La sesión {id} ya no está conectada.",
        "Session {id} finished undoing its changes. The ones that waited for it can go on." => {
            "La sesión {id} terminó de deshacer sus cambios. Las que esperaban por ella ya pueden seguir."
        }
        "The server took the script for session {id}, but this login can't see what became of it." => {
            "El servidor recibió el script de la sesión {id}, pero este inicio de sesión no puede ver qué fue de ella."
        }
        "The connection was lost: it isn't known whether the session was cut." => {
            "Se perdió la conexión: no se sabe si la sesión se cortó."
        }
        _ => return None,
    })
}

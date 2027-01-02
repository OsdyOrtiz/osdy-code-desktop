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
        "Look at your query" => "Mirar tu consulta",
        "Read the structure" => "Leer la estructura",
        "Write in the editor" => "Escribir en el editor",
        "Look in its memory" => "Buscar en su memoria",
        "Save in its memory" => "Guardar en su memoria",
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
        "Delete “{name}” and its files" => "Eliminar “{name}” y sus archivos",
        "Delete it, with its files on the server's disk" => {
            "Eliminarla, con sus archivos del disco del servidor"
        }
        "The database disappears from the server, and its files from the server's disk." => {
            "La base de datos desaparece del servidor, y sus archivos, del disco del servidor."
        }
        "There is no undo: without a backup, what it has is lost." => {
            "No se puede deshacer: sin una copia de seguridad, lo que tiene se pierde."
        }
        "Type “{name}” to confirm that it is deleted." => {
            "Escribe “{name}” para confirmar que se elimina."
        }
        "To delete its files too, bring it online first: offline, the server would take it out and leave them on the disk." => {
            "Para eliminar también sus archivos, ponla antes en línea: fuera de línea, el servidor la quitaría y los dejaría en el disco."
        }
        "This login can't see where its files are. The server deletes them all the same." => {
            "Este inicio de sesión no puede ver dónde están sus archivos. El servidor los elimina igual."
        }
        "Its files, which the server deletes from its disk:" => {
            "Sus archivos, que el servidor elimina de su disco:"
        }
        "The files it had, which the server deleted:" => {
            "Los archivos que tenía, que el servidor eliminó:"
        }
        "While someone is using it the script fails and changes nothing." => {
            "Mientras alguien la use, el script falla y no cambia nada."
        }
        "Finding out which database it is…" => "Averiguando cuál es la base de datos…",
        "Bring the database online first." => "Pon antes la base de datos en línea.",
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
        // Looking for a backup's file on the server.
        "There are no folders or .bak files here." => "No hay carpetas ni archivos .bak aquí.",
        "Only the server's folders and .bak files are shown." => {
            "Solo se muestran las carpetas y los archivos .bak del servidor."
        }
        "This login can't see the server's folders. Type the file's whole path, ending in .bak." => {
            "Este inicio de sesión no puede ver las carpetas del servidor. Escribe la ruta completa del archivo, terminada en .bak."
        }
        "This server keeps its backups in" => "Este servidor guarda las copias en",
        "It can also be in a network folder that the server can reach: \\\\computer\\folder\\backup.bak" => {
            "También puede estar en una carpeta de red a la que el servidor llegue: \\\\equipo\\carpeta\\copia.bak"
        }
        "The server's folder for backups doesn't exist, or the server can't open it: {folder}. These are its drives." => {
            "La carpeta de copias del servidor no existe, o el servidor no puede abrirla: {folder}. Estas son sus unidades."
        }
        "If it has some, the server may not be allowed to look in it." => {
            "Si los hay, puede que el servidor no tenga permiso para ver la carpeta."
        }
        "Save in this folder" => "Guardar en esta carpeta",
        "The server isn't allowed to open that path." => {
            "El servidor no tiene permiso para abrir esa ruta."
        }
        "The server can't find that path on its disks, or isn't allowed to see it." => {
            "El servidor no encuentra esa ruta en sus discos, o no tiene permiso para verla."
        }
        "The server can't reach that network folder." => {
            "El servidor no puede llegar a esa carpeta de red."
        }
        "It is the account SQL Server runs as, {account}, that has to have permission there, not yours." => {
            "Quien necesita permiso ahí es la cuenta con la que funciona SQL Server, {account}, no la tuya."
        }
        "It is the account SQL Server runs as that has to have permission there, not yours." => {
            "Quien necesita permiso ahí es la cuenta con la que funciona SQL Server, no la tuya."
        }
        "That account only exists on the server. In a network folder the permission goes to the server's computer: DOMAIN\\COMPUTER$." => {
            "Esa cuenta solo existe en el servidor. En una carpeta de red, el permiso se le da al equipo del servidor: DOMINIO\\EQUIPO$."
        }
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
        "Other ways to run" => "Otras formas de ejecutar",
        "Run and see the plan" => "Ejecutar y ver el plan",
        "See the plan without running" => "Ver el plan sin ejecutar",
        "As always, the selection or everything" => "Como siempre, la selección o todo",
        "It runs the script for real and measures each step" => {
            "Ejecuta el script de verdad y mide cada paso"
        }
        "It changes nothing in the database" => "No cambia nada en la base de datos",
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
        // An anonymized copy: what gentle_core says of it.
        "Person's name" => "Nombre de persona",
        "Given name" => "Nombre de pila",
        "Surname" => "Apellido",
        "Company name" => "Nombre de empresa",
        "Email" => "Correo",
        "Phone" => "Teléfono",
        "Identity number" => "Identificación",
        "Bank account or card" => "Cuenta bancaria o tarjeta",
        "License plate or policy" => "Placa o póliza",
        "Address" => "Dirección",
        "IP address" => "Dirección IP",
        "Birth date" => "Fecha de nacimiento",
        "Private information" => "Dato privado",
        "Free text" => "Texto libre",
        "Binary" => "Binario",
        "Can't be read" => "No se puede leer",
        "No signs" => "Sin señales",
        "Invented name" => "Nombre inventado",
        "Invented given name" => "Nombre de pila inventado",
        "Invented surname" => "Apellido inventado",
        "Invented company" => "Empresa inventada",
        "Invented email" => "Correo inventado",
        "Phone with the same format" => "Teléfono con el mismo formato",
        "Number with the same format" => "Número con el mismo formato",
        "Invented address" => "Dirección inventada",
        "Shifted date" => "Fecha corrida",
        "Fixed text" => "Texto fijo",
        "Empty it" => "Vaciar",
        "Leave as is" => "Dejar como está",
        "Its name and its sample say it." => "Lo dicen su nombre y su muestra.",
        "Its sample says it, though its name doesn't." => {
            "Lo dice su muestra, aunque su nombre no."
        }
        "Only its name says it: the sample doesn't look like it." => {
            "Solo lo dice su nombre: la muestra no se le parece."
        }
        "Its name says one thing and its sample another." => {
            "Su nombre dice una cosa y su muestra otra."
        }
        "Part of the sample looks like it." => "Una parte de la muestra se le parece.",
        "The sample has too few values to tell." => {
            "La muestra tiene muy pocos valores para saberlo."
        }
        "The sample has no values, but the table may have some." => {
            "La muestra no tiene valores, pero la tabla puede tener alguno."
        }
        "It is text written by hand: it may say anything about anyone." => {
            "Es texto escrito a mano: puede decir cualquier cosa de cualquiera."
        }
        "It may have someone's name inside." => "Puede tener el nombre de alguien dentro.",
        "It keeps JSON, with several fields inside." => {
            "Guarda JSON, con varios campos dentro. La app no cambia campos sueltos, solo la columna entera."
        }
        "It keeps XML, with several fields inside." => {
            "Guarda XML, con varios campos dentro. La app no cambia campos sueltos, solo la columna entera."
        }
        "It keeps files or bytes: the app can't see what they have inside." => {
            "Guarda archivos o bytes: la app no puede ver qué tienen dentro."
        }
        "The app can't read this type." => "La app no puede leer este tipo.",
        "It is encrypted: the app can't read it." => "Está cifrada: la app no puede leerla.",
        "It is private information: someone could be recognized by it." => {
            "Es un dato privado: alguien podría reconocerse por él."
        }
        "It looks personal, but the usual change doesn't fit this column." => {
            "Parece personal, pero el cambio habitual no cabe en esta columna."
        }
        "The columns tied to it by a foreign key don't look the same." => {
            "Las columnas unidas a ella por una clave foránea no parecen lo mismo."
        }
        "A column with the same name in another table looks personal." => {
            "Una columna con el mismo nombre en otra tabla parece personal."
        }
        "Most of its dates are old and spread, as birth dates are." => {
            "La mayoría de sus fechas son antiguas y dispersas, como las de nacimiento."
        }
        "It has text in an alphabet the app knows no names of." => {
            "Tiene texto en un alfabeto del que la app no conoce nombres."
        }
        "It has no values in the whole table." => "No tiene valores en toda la tabla.",
        "The server writes it by itself." => "La escribe el propio servidor.",
        "Neither its name nor its sample look like a person's." => {
            "Ni su nombre ni su muestra parecen de una persona."
        }
        "Looking at the server" => "Consultando el servidor",
        "Making a temporary copy" => "Haciendo la copia temporal",
        "Reading the structure and some rows" => "Leyendo la estructura y algunas filas",
        "Inventing the new values" => "Inventando los valores nuevos",
        "Looking for real values and problems" => "Buscando valores reales y problemas",
        "Creating the new database" => "Creando la base nueva",
        "Creating the tables" => "Creando las tablas",
        "Filling the tables" => "Llenando las tablas",
        "Creating indexes, keys and modules" => "Creando índices, claves y módulos",
        "Checking the new database" => "Comprobando la base nueva",
        "Opening the new database" => "Abriendo la base nueva",
        "Dropping the temporary copy" => "Borrando la copia temporal",
        "It has values too long for this change." => {
            "Tiene valores demasiado largos para este cambio."
        }
        "Some of its values have no invented one." => {
            "Algunos de sus valores no tienen uno inventado."
        }
        "Some new values don't fit in it, or it can't hold their letters." => {
            "Algunos valores nuevos no caben en ella, o no puede guardar sus letras."
        }
        "Some values would be repeated, and it doesn't allow it." => {
            "Algunos valores se repetirían, y no lo permite."
        }
        "The invented values don't pass it: it is created without checking." => {
            "Los valores inventados no la cumplen: se crea sin comprobar."
        }
        "It has real values of another column that is changed." => {
            "Tiene valores reales de otra columna que se cambia."
        }
        "It has emails inside." => "Tiene correos dentro.",
        "It has known names inside." => "Tiene nombres conocidos dentro.",
        "It has known phones or numbers inside." => "Tiene teléfonos o números conocidos dentro.",
        "It has known values among its words." => "Tiene valores conocidos entre sus palabras.",
        "The fixed text is a real value of the source: write another one." => {
            "El texto fijo es un valor real del origen: escribe otro."
        }
        "It has a real value written in its code." => "Tiene un valor real escrito en su código.",
        "There are too few codes like these: each takes a real one of another." => {
            "Hay muy pocos códigos así: cada uno toma el real de otro."
        }
        "Some of its values say nothing of anyone and stay." => {
            "Algunos de sus valores no dicen nada de nadie y se quedan."
        }
        "Its invented values can be repeated, or be a real one of another." => {
            "Sus valores inventados pueden repetirse, o ser uno real de otro."
        }
        "The new database isn't empty: the server's model has something." => {
            "La base nueva no está vacía: la base model del servidor tiene algo."
        }
        "It doesn't have all of its rows." => "No tiene todas sus filas.",
        "Some of its values were lost." => "Se perdieron algunos de sus valores.",
        "It still has original values." => "Todavía tiene valores originales.",
        "It has values that weren't invented." => "Tiene valores que no se inventaron.",
        "Some of its rows aren't the expected ones." => {
            "Algunas de sus filas no son las esperadas."
        }
        "Some trigger is on." => "Hay algún desencadenador activo.",
        "The copy with the real data is still on the server." => {
            "La copia con los datos reales sigue en el servidor."
        }
        "The server didn't check all of the foreign keys." => {
            "El servidor no comprobó todas las claves foráneas."
        }
        "No matches in what was looked at." => "Sin coincidencias en lo revisado.",
        "There is already a database with that name, or it can't be one." => {
            "Ya hay una base de datos con ese nombre, o no puede ser uno."
        }
        "Your login may not create databases on this server." => {
            "Tu inicio de sesión no puede crear bases de datos en este servidor."
        }
        "This server doesn't restore backups from its own disks." => {
            "Este servidor no restaura copias de seguridad de sus propios discos."
        }
        "The file has no backup that can be read." => {
            "El archivo no tiene ninguna copia de seguridad que se pueda leer."
        }
        "It isn't a full backup." => "No es una copia de seguridad completa.",
        "The backup was cut or is damaged." => "La copia de seguridad quedó cortada o está dañada.",
        "The backup comes from a newer version of SQL Server than this one." => {
            "La copia de seguridad viene de una versión de SQL Server más nueva que esta."
        }
        "The backup is split in several files: only whole ones can be used." => {
            "La copia de seguridad está repartida en varios archivos: solo se pueden usar las que están en uno."
        }
        "The backup is encrypted and this server doesn't have its certificate." => {
            "La copia de seguridad está cifrada y este servidor no tiene su certificado."
        }
        "The server has no room for the temporary copy." => {
            "El servidor no tiene espacio para la copia temporal."
        }
        "The database isn't available." => "La base de datos no está disponible.",
        "Your login isn't an owner of the database." => {
            "Tu inicio de sesión no es dueño de la base de datos."
        }
        "This edition of SQL Server takes no snapshots: use a backup." => {
            "Esta edición de SQL Server no toma instantáneas: usa una copia de seguridad."
        }
        "The database has files that a snapshot can't have: use a backup." => {
            "La base de datos tiene archivos que una instantánea no puede tener: usa una copia de seguridad."
        }
        "A security policy may hide rows of this database: use a backup." => {
            "Una política de seguridad puede ocultar filas de esta base: usa una copia de seguridad."
        }
        "It uses {name}, which isn't copied." => "Usa {name}, que no se copia.",
        "It was renamed: it is created with its first name, {name}." => {
            "Se le cambió el nombre: se crea con el primero que tuvo, {name}."
        }
        "The foreign key {name}: what it points to isn't copied." => {
            "La clave foránea {name}: no se copia aquello a lo que apunta."
        }
        "The check {name}: it can't be read." => "La restricción {name}: no se puede leer.",
        "The default of {name}: it can't be read." => {
            "El valor predeterminado de {name}: no se puede leer."
        }
        "An index of a special kind: {name}." => "Un índice de un tipo especial: {name}.",
        "A history table: it repeats the personal data of its table." => {
            "Una tabla de historial: repite los datos personales de su tabla."
        }
        "A memory-optimized table, with its rows." => {
            "Una tabla optimizada para memoria, con sus filas."
        }
        "An external table." => "Una tabla externa.",
        "A ledger table, with its rows." => {
            "Una tabla de libro de contabilidad (ledger), con sus filas."
        }
        "A graph table, with its rows." => "Una tabla de grafos, con sus filas.",
        "A FileTable, with its files." => "Una FileTable, con sus archivos.",
        "A table with a column set, with its rows." => {
            "Una tabla con un conjunto de columnas (column set), con sus filas."
        }
        "A type of its own made in .NET, and what uses it." => {
            "Un tipo propio hecho en .NET, y lo que lo usa."
        }
        "A table type, or code that uses one." => "Un tipo de tabla, o código que usa uno.",
        "Its definition is encrypted, or this login can't see it." => {
            "Su definición está cifrada, o este inicio de sesión no puede verla."
        }
        "It uses another database or server, maybe the original." => {
            "Usa otra base de datos u otro servidor, quizá la original."
        }
        "It runs text that isn't known until then: it may reach another database." => {
            "Ejecuta texto que no se conoce hasta ese momento: puede llegar a otra base de datos."
        }
        "It reads files or other servers." => "Lee archivos u otros servidores.",
        "A synonym: it may point to another database, maybe the original." => {
            "Un sinónimo: puede apuntar a otra base de datos, quizá la original."
        }
        "A trigger: it is copied turned off, and stays so." => {
            "Un desencadenador: se copia apagado, y así queda."
        }
        "Its history: it is copied as an ordinary table." => {
            "Su historial: se copia como una tabla común."
        }
        "Its change data capture, with the changes it kept." => {
            "Su captura de cambios (CDC), con los cambios que guardó."
        }
        "Its change tracking." => "Su seguimiento de cambios.",
        "Its partitions: it is copied whole." => "Sus particiones: se copia entera.",
        "Its filegroup: it goes to the default one." => {
            "Su grupo de archivos: va al predeterminado."
        }
        "Some options of its indexes." => "Algunas opciones de sus índices.",
        "Its compression." => "Su compresión.",
        "Its sparse storage." => "Su almacenamiento disperso (sparse).",
        "Its FILESTREAM storage: it is copied as an ordinary column." => {
            "Su almacenamiento FILESTREAM: se copia como una columna común."
        }
        "Its XML schema: any XML fits in it." => "Su esquema XML: admite cualquier XML.",
        "The rule bound to it." => "La regla vinculada a ella.",
        "Its mask: everyone sees what it has." => "Su máscara: todos ven lo que tiene.",
        "Its encryption: it is created without it, and empty." => {
            "Su cifrado: se crea sin él, y vacía."
        }
        "That it isn't for replication." => "Que no es para replicación.",
        "It may have saved a rowversion, and those are made again." => {
            "Puede haber guardado un rowversion, y esos se hacen de nuevo."
        }
        "An index of a view." => "Un índice de una vista.",
        "An index that was disabled." => "Un índice que estaba deshabilitado.",
        "The database's options, but its collation and compatibility level: the server's are used." => {
            "Las opciones de la base, salvo su intercalación y su nivel de compatibilidad: se usan las del servidor."
        }
        "Query Store: it may keep real values. It is off in the new one." => {
            "Almacén de consultas: puede guardar valores reales. En la nueva está apagado."
        }
        "Statistics: they keep real values. The server makes them again." => {
            "Estadísticas: guardan valores reales. El servidor las hace de nuevo."
        }
        "Descriptions and other extended properties: they are free text." => {
            "Descripciones y otras propiedades extendidas: son texto libre."
        }
        "Users." => "Usuarios.",
        "Database roles." => "Roles de la base.",
        "Permissions." => "Permisos.",
        "Security policies." => "Políticas de seguridad.",
        "Service Broker's queues and services." => "Colas y servicios de Service Broker.",
        ".NET assemblies." => "Ensamblados de .NET.",
        "Keys and certificates." => "Claves y certificados.",
        "Full-text catalogs." => "Catálogos de texto completo.",
        "XML schema collections." => "Colecciones de esquemas XML.",
        "Rules and defaults of their own." => "Reglas y valores predeterminados sueltos.",
        "What the server is and allows" => "Qué es el servidor y qué permite",
        "What the file is" => "Qué es el archivo",
        "The backups of the file" => "Las copias de seguridad del archivo",
        "The files of the backup" => "Los archivos de la copia de seguridad",
        "The certificates of the backup" => "Los certificados de la copia de seguridad",
        "What the source is" => "Qué es el origen",
        "The files of the source" => "Los archivos del origen",
        "The room on the disks" => "El espacio de los discos",
        "The room on the disk" => "El espacio del disco",
        "The room it needs" => "El espacio que necesita",
        "The temporary copy, with the real data" => "La copia temporal, con los datos reales",
        "A database for the lists" => "Una base para las equivalencias",
        "The source as it is now" => "El origen como está ahora",
        "What the copy is" => "Qué es la copia",
        "Its options" => "Sus opciones",
        "Its security policies, off" => "Sus políticas de seguridad, apagadas",
        "The structure" => "La estructura",
        "The columns" => "Las columnas",
        "Some rows" => "Algunas filas",
        "The columns without values" => "Las columnas sin valores",
        "Session settings" => "Opciones de la sesión",
        "Without the lists of another try" => "Sin las equivalencias de otro intento",
        "Words to invent with" => "Palabras para inventar",
        "List of values" => "Tabla de equivalencias",
        "Longest values" => "Valores más largos",
        "Real values" => "Valores reales",
        "Invented values" => "Valores inventados",
        "numbers" => "números",
        "phones" => "teléfonos",
        "emails" => "correos",
        "names" => "nombres",
        "first names" => "nombres de pila",
        "surnames" => "apellidos",
        "companies" => "empresas",
        "addresses" => "direcciones",
        "dates" => "fechas",
        "Values without an invented one that fits" => "Valores sin uno inventado que quepa",
        "Repeated values" => "Valores repetidos",
        "Checks the new values break" => "Restricciones que los valores nuevos no cumplen",
        "Real values to look for" => "Valores reales que se buscan",
        "Real values in what stays as it is" => "Valores reales en lo que queda igual",
        "Real values inside the texts that stay" => {
            "Valores reales dentro de los textos que quedan"
        }
        "Real values written in the code" => "Valores reales escritos en el código",
        "The new database, closed to others" => "La base nueva, cerrada para los demás",
        "With a small log" => "Con un registro pequeño",
        "Nothing in it yet" => "Todavía sin nada dentro",
        "What the tables use" => "Lo que usan las tablas",
        "Rows" => "Filas",
        "Keys and indexes" => "Claves e índices",
        "Foreign key" => "Clave foránea",
        "View, procedure, function or trigger" => "Vista, procedimiento, función o desencadenador",
        "All the rows" => "Todas las filas",
        "Only invented values" => "Solo valores inventados",
        "Row by row" => "Fila por fila",
        "Foreign keys and triggers" => "Claves foráneas y desencadenadores",
        "With the real data" => "Con los datos reales",
        "Open to everyone" => "Abierta para todos",
        "Without its mark" => "Sin su marca",
        "What is left on the server" => "Lo que queda en el servidor",
        "- {name}: only a million rows were looked at inside its texts." => {
            "- {name}: dentro de sus textos solo se miró un millón de filas."
        }
        "A backup (.bak)" => "Una copia de seguridad (.bak)",
        "A column can't take what was chosen." => "Una columna no admite lo que se eligió.",
        "A column has no decision." => "Una columna no tiene decisión.",
        "A database of this server" => "Una base de este servidor",
        "A new database is made with the personal data already changed. The source isn't modified." => {
            "Se crea una base de datos nueva con los datos personales ya cambiados. El origen no se modifica."
        }
        "An anonymized copy was left halfway" => "Una copia anónima quedó a medias",
        "An anonymized copy was left halfway on this server, maybe with real data." => {
            "En este servidor quedó a medias una copia anónima, quizá con datos reales."
        }
        "Anonymized copy: {name}" => "Copia anonimizada: {name}",
        "Another column is called “{name}”." => "Otra columna se llama “{name}”.",
        "Back to the columns" => "Volver a las columnas",
        "Before and after" => "Antes y después",
        "Bring it in" => "Traer",
        "Bring some in…" => "Traer alguna…",
        "Cancel and drop" => "Cancelar y borrar",
        "Cancel and leave it" => "Cancelar y dejarla",
        "Cancel the anonymization?" => "¿Cancelar la anonimización?",
        "Change" => "Se cambian",
        "Check it" => "Comprobar",
        "Choose…" => "Elegir…",
        "Confirm that you do it in production." => "Confirma que lo haces en producción.",
        "Copying" => "Copiando",
        "Create “{name}”" => "Crear “{name}”",
        "Decide them again" => "Decidirlas otra vez",
        "Decide what happens to each column" => "Decide qué pasa con cada columna",
        "Decided by {person}." => "Decidido por {person}.",
        "Disconnect and leave it" => "Desconectar y dejarla",
        "Do it here anyway" => "Hacerlo aquí igualmente",
        "Drop and disconnect" => "Borrar y desconectar",
        "Drop and quit" => "Borrar y salir",
        "Drop it" => "Borrar",
        "Drop it now" => "Borrarla ahora",
        "Drop the temporary copy" => "Borrar la copia temporal",
        "Drop them" => "Borrarlas",
        "Drop them now" => "Borrarlas ahora",
        "Each date moves on its own: the time between two dates of a row isn't kept." => {
            "Cada fecha se corre por su cuenta: no se conserva el tiempo entre dos fechas de una fila."
        }
        "Empty and closed to others, with the same tables, keys, views and procedures." => {
            "Vacía y cerrada para los demás, con las mismas tablas, claves, vistas y procedimientos."
        }
        "Error {number} in “{step}”: {what}" => "Error {number} en “{step}”: {what}",
        "Every table has as many rows as the original. They were compared with the expected ones, without how many times an equal one is repeated and without the columns that were emptied or that the server writes. The server checked the foreign keys it had checked in the original." => {
            "Cada tabla tiene tantas filas como la original. Se compararon con las esperadas, sin contar cuántas veces se repite una fila igual y sin las columnas vaciadas ni las que escribe el servidor. El servidor comprobó las claves foráneas que tenía comprobadas en la original."
        }
        "Everything is copied." => "Se copia todo.",
        "Example" => "Ejemplo",
        "Fill it table by table, already changed" => "Llenarla tabla por tabla, ya cambiada",
        "Fill the tables" => "Llenar las tablas",
        "Filling “{name}”" => "Llenando “{name}”",
        "Filter by table, column or type" => "Filtrar por tabla, columna o tipo",
        "Free some and start again." => "Libera un poco y empieza de nuevo.",
        "From the backup {path}, which still has the real data." => {
            "De la copia de seguridad {path}, que sigue teniendo los datos reales."
        }
        "Go on" => "Continuar",
        "Go on with it" => "Seguir",
        "How to go on" => "Cómo seguir",
        "I have read it" => "Lo leí",
        "I have read it: leave it so" => "Lo leí: dejarlo así",
        "If it went through another computer before getting here, delete it there too." => {
            "Si pasó por otro equipo antes de llegar aquí, bórrala también de ahí."
        }
        "In all" => "En total",
        "In the column that changed no original value was found." => {
            "En la columna cambiada no se encontró ningún valor original."
        }
        "In the columns you left as they are nothing changes, even if someone wrote a personal detail in them. A surname alone, or a name written in another way, isn't found." => {
            "En las columnas que dejaste igual no se cambia nada, aunque alguien haya escrito ahí un dato personal. Un apellido suelto, o un nombre escrito de otra forma, no se encuentra."
        }
        "In the {count} columns that changed no original value was found." => {
            "En las {count} columnas cambiadas no se encontró ningún valor original."
        }
        "Indexes, keys and code" => "Índices, claves y código",
        "Inside the texts of these tables only a million rows were looked at: {names}." => {
            "Dentro de los textos de estas tablas solo se miró un millón de filas: {names}."
        }
        "Invented numbers may not pass a check digit." => {
            "Los números inventados pueden no pasar una validación de dígito verificador."
        }
        "Inventing the new values and looking for the real ones" => {
            "Inventando los valores nuevos y buscando los reales"
        }
        "It counts the rows of each table, compares them with the expected ones, without how many times an equal one is repeated, and looks for original values in the columns that change. The server checks the foreign keys it had checked in the original." => {
            "Cuenta las filas de cada tabla, las compara con las esperadas, sin contar cuántas veces se repite una fila igual, y busca valores originales en las columnas que se cambian. El servidor comprueba las claves foráneas que tenía comprobadas en la original."
        }
        "It doesn't keep the city." => "No conserva la ciudad.",
        "It doesn't look at the gender of the real name, nor match the person's email." => {
            "No mira el género del nombre real, ni coincide con el correo de la persona."
        }
        "It ends in .invalid: a message never gets to anyone." => {
            "Termina en .invalid: nunca le llega un mensaje a nadie."
        }
        "It had made these, or was about to. When you connect to that server again, the app looks for them." => {
            "Había creado estas, o estaba por hacerlo. Cuando vuelvas a conectarte a ese servidor, la app las busca."
        }
        "It has the code of your database and the fixed texts you typed, and none of the values that were read." => {
            "Tiene el código de tu base y los textos fijos que escribiste, y ninguno de los valores que se leyeron."
        }
        "It has the name this run gave it, but not its mark: the app can't prove that it is its own, and doesn't drop it unless you write its name." => {
            "Tiene el nombre que se le dio en este proceso, pero no su marca: la app no puede probar que es suya, y no la borra si no escribes su nombre."
        }
        "It can't be known whether it is still there: this login can't see the databases of others. Its record stays." => {
            "No se puede saber si sigue ahí: este inicio de sesión no puede ver las bases de otros. Su registro se conserva."
        }
        "It is offline, so it can't be known whether it is this run's. The app doesn't drop it: its files would stay on the server's disk. Bring it online, and the app looks at it again on the next connection." => {
            "Está fuera de línea, así que no se puede saber si es de este proceso. La app no la borra: sus archivos quedarían en el disco del servidor. Ponla en línea y la app la revisa otra vez en la próxima conexión."
        }
        "It can't be known whether it is the one this run made: its mark can't be read, or something of it isn't as it was. The app doesn't drop it, and its record stays." => {
            "No se puede saber si es la que creó este proceso: su marca no se puede leer, o algo de ella no está como estaba. La app no la borra, y su registro se conserva."
        }
        "It has the name this run gave to its own and is another's: the app doesn't touch it." => {
            "Tiene el nombre que este proceso le dio a la suya y es de otro: la app no la toca."
        }
        "It has the name you wanted for the new one and isn't of this run: the app doesn't touch it." => {
            "Tiene el nombre que querías para la nueva y no es de este proceso: la app no la toca."
        }
        "It is a foreign key: it takes the rule of the column it points to and gives the same values." => {
            "Es una clave foránea: toma la regla de la columna a la que apunta y da los mismos valores."
        }
        "It is a large database: it can take many hours." => {
            "Es una base grande: puede tardar muchas horas."
        }
        "It is an error of the app, not of your decisions: it would be so again." => {
            "Es un error de la app, no de tus decisiones: volvería a pasar."
        }
        "It is dropped at the end; if you cancel, you choose whether to drop it or to leave it. While it exists, the temporary copy has the real data: if the app closes suddenly, it stays on the server." => {
            "Se borra al terminar; si cancelas, eliges si borrarla o dejarla. Mientras exista, la copia temporal tiene los datos reales: si la app se cierra de golpe, queda en el servidor."
        }
        "It is on this server, with the data of all your customers, and this app doesn't delete backup files. If you don't need it here any more, delete it on the server:" => {
            "Está en este servidor, con los datos de todos tus clientes, y esta app no borra archivos de copias de seguridad. Si ya no la necesitas aquí, bórrala en el servidor:"
        }
        "It is read from a snapshot of this moment, which is dropped at the end: what changes meanwhile isn't copied." => {
            "Se lee de una foto de este momento, que se borra al terminar: lo que cambie mientras tanto no se copia."
        }
        "It isn't known what is left on the server" => "No se sabe qué quedó en el servidor",
        "It isn't repeated, and neither are its new values: that is why it can't be emptied nor have a fixed text." => {
            "No se repite, y los valores nuevos tampoco: por eso no se puede vaciar ni poner un texto fijo."
        }
        "It isn't the database of this run." => "No es la base de este proceso.",
        "It keeps its signs and how many digits it has, so the size of an amount can be told. Invented numbers may not pass a check digit." => {
            "Conserva sus signos y cuántos dígitos tiene, así que se nota el tamaño de un monto. Los números inventados pueden no pasar una validación de dígito verificador."
        }
        "It moves up to 180 days: the year and the age can almost be told." => {
            "Se corre hasta 180 días: el año y la edad casi se adivinan."
        }
        "With what is left for the rest of the server, it needs {need} and there are {free} free." => {
            "Con lo que se deja libre para el resto del servidor, necesita {need} y hay {free} libres."
        }
        "It says which databases were made, in case the app closes: nothing goes on without it. Check the disk and the permissions of the app's folder." => {
            "Dice qué bases se crearon, por si la app se cierra: sin eso no se sigue. Revisa el disco y los permisos de la carpeta de la app."
        }
        "It starts again with the same temporary copy, your decisions and the same invented values. The new database is dropped and filled from the first table: of one that was left halfway, nobody can prove which tables are right." => {
            "Se empieza de nuevo con la misma copia temporal, tus decisiones y los mismos valores inventados. La base nueva se borra y se llena desde la primera tabla: en una que quedó a medias, nadie puede probar qué tablas están bien."
        }
        "It starts with 0, so it is nobody's. The code of the country stays. An application that checks the first digit refuses it." => {
            "Empieza con 0, así que no es de nadie. El código del país se queda. Una aplicación que revise el primer dígito lo rechaza."
        }
        "It stopped before the next table. Free some room and start again." => {
            "Se detuvo antes de la tabla siguiente. Libera espacio y empieza de nuevo."
        }
        "It takes {need} on the server's disk, where there are {free} free." => {
            "Ocupa {need} en el disco del servidor, donde hay {free} libres."
        }
        "It takes {need} on the server's disk. This login can't see how much is free." => {
            "Ocupa {need} en el disco del servidor. Este inicio de sesión no puede ver cuánto hay libre."
        }
        "It was cancelled" => "Se canceló",
        "Before creating the new database, and not again at the end, known names, emails, phones and numbers were looked for in the column that stays as it is and in the code that is copied." => {
            "Antes de crear la base nueva, y no otra vez al final, se buscaron nombres, correos, teléfonos y números conocidos en la columna que queda igual y en el código que se copia."
        }
        "Before creating the new database, and not again at the end, known names, emails, phones and numbers were looked for in the {count} columns with text or long numbers that stay as they are and in the code that is copied." => {
            "Antes de crear la base nueva, y no otra vez al final, se buscaron nombres, correos, teléfonos y números conocidos en las {count} columnas con texto o números largos que quedan igual y en el código que se copia."
        }
        "Leave it for another day" => "Dejarlo para otro día",
        "Look on the server" => "Buscar en el servidor",
        "Make a backup…" => "Hacer copia de seguridad…",
        "Make the backup of “{name}”, not of the original." => {
            "Haz la copia de seguridad de “{name}”, no de la original."
        }
        "Mark as read what was found." => "Marca como leído lo que se encontró.",
        "Missing:" => "Falta:",
        "Name of the new database" => "Nombre de la base nueva",
        "Neither the server's disk nor its tempdb is wiped: what was there may be recovered from the disk." => {
            "El disco del servidor y su tempdb no se borran a fondo: lo que estuvo ahí podría recuperarse del disco."
        }
        "New database" => "Base nueva",
        "No column changes." => "No se cambia ninguna columna.",
        "No column stays as it is." => "Ninguna columna queda igual.",
        "No column with text or long numbers stays as it is." => {
            "Ninguna columna con texto o números largos queda igual."
        }
        "No, thanks" => "No, gracias",
        "None is left undecided." => "No queda ninguna sin decidir.",
        "Not copied" => "No se copia",
        "Not copied, or not as it was" => "No se copia, o no como estaba",
        "Nothing can be seen here: the folder has no backups, it doesn't exist or this login may not look at it. You can type the file's whole path." => {
            "Aquí no se ve nada: la carpeta no tiene copias de seguridad, no existe o este inicio de sesión no puede verla. Puedes escribir la ruta completa del archivo."
        }
        "Nothing of it is left on the server" => "No quedó nada en el servidor",
        "Nothing of the new database exists yet: what is found now can still be decided in another way." => {
            "Todavía no existe nada de la base nueva: lo que se encuentre ahora aún se puede decidir de otra forma."
        }
        "Only then is the new one opened. If something fails before, you are asked what to do with it." => {
            "Solo entonces se abre la nueva. Si algo falla antes, te pregunta qué hacer con ella."
        }
        "Open a query" => "Abrir una consulta",
        "Open the new database" => "Abrir la base nueva",
        "Other dates" => "Otras fechas",
        "Procedures, views and functions are copied as they are: if they have a name or an email written in their code, it is still there." => {
            "Los procedimientos, vistas y funciones se copian tal cual: si tienen un nombre o un correo escrito en el código, sigue ahí."
        }
        "Progress" => "Progreso",
        "Proposed by the app, confirmed all at once by {person}" => {
            "Propuestas por la app, confirmadas en grupo por {person}"
        }
        "Quit and leave it" => "Salir y dejarla",
        "Read the columns" => "Leer columnas",
        "Real data" => "Datos reales",
        "Relation" => "Relación",
        "Reserved" => "Reservado",
        "Restore and read the columns" => "Restaurar y leer columnas",
        "Room on the server's disk" => "Espacio en el disco del servidor",
        "Rows of the sample" => "Filas de la muestra",
        "Rule" => "Regla",
        "Same as {name}" => "Igual que {name}",
        "Save the report…" => "Guardar el informe…",
        "See what is left" => "Ver qué quedó",
        "Shifted dates are near the real ones: the age almost doesn't change." => {
            "Las fechas quedan cerca de las reales: la edad casi no cambia."
        }
        "Somebody changed it meanwhile. Start from the beginning to decide on what is there now." => {
            "Alguien la cambió mientras tanto. Empieza desde el principio para decidir sobre lo que hay ahora."
        }
        "Someone who knows your customers could recognize one by their amounts, their dates or their city, which stay as they are." => {
            "Alguien que conoce a tus clientes podría reconocer a uno por sus montos, sus fechas o su ciudad, que quedan iguales."
        }
        "Source" => "Origen",
        "Start again" => "Empezar de nuevo",
        "Stay as is" => "Quedan igual",
        "Steps" => "Pasos",
        "Stop and drop" => "Detener y borrar",
        "Stop the anonymization?" => "¿Detener la anonimización?",
        "Stopping… The server undoes what it was doing." => {
            "Deteniendo… El servidor deshace lo que estaba haciendo."
        }
        "Temporary copy" => "Copia temporal",
        "The app closed, or you left it for another day. This is what it left on the server." => {
            "La app se cerró, o lo dejaste para otro día. Esto es lo que quedó en el servidor."
        }
        "The app quits once they are dropped. The original and the backup aren't touched." => {
            "La app se cierra cuando terminan de borrarse. El original y la copia de seguridad no se tocan."
        }
        "The original, and its backups, still have everything." => {
            "La base original y sus copias de seguridad siguen teniendo todo."
        }
        "The backup still has the real data" => {
            "La copia de seguridad sigue teniendo los datos reales"
        }
        "The columns of a foreign key would change in different ways." => {
            "Las columnas de una clave foránea cambiarían de formas distintas."
        }
        "The connection was lost" => "Se perdió la conexión",
        "The copy with the real data is still on the server" => {
            "La copia con los datos reales sigue en el servidor"
        }
        "The lists of real values beside the invented ones. While it exists, they can be read." => {
            "Las equivalencias: cada valor real junto al inventado. Mientras exista, se pueden leer."
        }
        "The names of the databases can't be used." => {
            "Los nombres de las bases no se pueden usar."
        }
        "The new database isn't right, and it can't be used" => {
            "La base nueva no está bien, y no se puede usar"
        }
        "The new database, finished and open." => "La base nueva, terminada y abierta.",
        "The new database, unfinished or unchecked. Don't use it." => {
            "La base nueva, sin terminar o sin comprobar. No la uses."
        }
        "The original and the backup are as they were." => {
            "El original y la copia de seguridad están como estaban."
        }
        "The original and the backup aren't touched." => {
            "El original y la copia de seguridad no se tocan."
        }
        "The real values of the columns that change are never written in the new database: neither in its files nor in its log." => {
            "Los valores reales de las columnas que se cambian nunca se escriben en la base nueva: ni en sus archivos ni en su registro."
        }
        "The same value gives always the same result in every table, so the relations go on working. The examples are real data: they are read to be shown here and aren't saved." => {
            "Un mismo valor da siempre el mismo resultado en todas las tablas, así las relaciones siguen funcionando. Los ejemplos son datos reales: se leen para mostrarlos aquí y no se guardan."
        }
        "The sample has no values." => "La muestra no tiene valores.",
        "The script that is going to run" => "El script que se va a ejecutar",
        "The server didn't answer what was asked" => {
            "El servidor no respondió lo que se le preguntó"
        }
        "The server didn't create this code" => "El servidor no creó este código",
        "The server undoes by itself what was halfway." => {
            "El servidor deshace por su cuenta lo que estaba a medias."
        }
        "The server's disk is nearly full" => "El disco del servidor está casi lleno",
        "The snapshot of the original. While it exists, the data of your customers are in it." => {
            "La foto del original. Mientras exista, los datos de tus clientes están en ella."
        }
        "The structure has something that nobody described." => {
            "La estructura tiene algo que nadie describió."
        }
        "The structure isn't the one you decided on" => "La estructura no es la que decidiste",
        "The temporary copy" => "La copia temporal",
        "The temporary copy was dropped." => "La copia temporal se borró.",
        "The temporary copy, with the real data, isn't there any more." => {
            "La copia temporal, con los datos reales, ya no está."
        }
        "The temporary copy. While it exists, the data of your customers are on this server." => {
            "La copia temporal. Mientras exista, los datos de tus clientes están en este servidor."
        }
        "The {count} columns are decided" => "Las {count} columnas están decididas",
        "Their data go as they are to the new database: numbers, dates and codes that don't look like people's." => {
            "Sus datos pasan tal cual a la base nueva: números, fechas y códigos que no parecen de personas."
        }
        "There are no columns here." => "No hay columnas aquí.",
        "There is already a database “{name}”: choose another name. One is never replaced here." => {
            "Ya hay una base de datos “{name}”: elige otro nombre. Aquí nunca se reemplaza una."
        }
        "There is no room left on the server's disk." => {
            "No queda espacio en el disco del servidor."
        }
        "There were matches, and you left them so." => "Hubo coincidencias, y las dejaste así.",
        "These change together with it, by their foreign keys: {names}." => {
            "Estas cambian junto con ella, por sus claves foráneas: {names}."
        }
        "These databases are on the server:" => "En el servidor quedan estas bases de datos:",
        "They change" => "Se cambian",
        "They stay as they are" => "Quedan igual",
        "This computer couldn't write its record" => "Este equipo no pudo escribir su registro",
        "This connection goes to another server now" => "Esta conexión ahora va a otro servidor",
        "This connection is production. Reading the whole database loads the server your customers use, the new one takes its disk and, while the snapshot exists, the first change to each page is slower. It is better to take a backup to a test server and do it there." => {
            "Esta conexión es producción. Leer la base entera carga el servidor que usan tus clientes, la base nueva ocupa su disco y, mientras exista la foto, el primer cambio de cada página es más lento. Es mejor llevar una copia de seguridad a un servidor de pruebas y hacerlo allá."
        }
        "This connection is production. Restoring and reading the whole database loads the server your customers use, and both copies take its disk. It is better to take the backup to a test server and do it there." => {
            "Esta conexión es producción. Restaurar y leer la base entera carga el servidor que usan tus clientes, y las dos copias ocupan su disco. Es mejor llevar la copia de seguridad a un servidor de pruebas y hacerlo allá."
        }
        "This database is on the server:" => "En el servidor queda esta base de datos:",
        "This filtered index will have other rows: its filter compares a column that changes." => {
            "Este índice filtrado tendrá otras filas: su filtro compara una columna que se cambia."
        }
        "This is what is going to happen" => "Esto es lo que va a pasar",
        "This isn't said of the ones whose invented values may be a real one of another, nor of the values that stayed for saying nothing of anyone: they are below." => {
            "No se dice de las columnas cuyo valor inventado puede ser el real de otro, ni de los valores que se quedaron por no decir nada de nadie: están más abajo."
        }
        "To read it, two temporary databases are made: “{names}”. The snapshot has the real data as they are now, and the other one will have the real values beside the invented ones." => {
            "Para leerla se crean dos bases temporales: “{names}”. La foto tiene los datos reales como están ahora, y la otra tendrá los valores reales junto a los inventados."
        }
        "To see the columns the backup has to be restored: it stays as “{names}”, with the real data and open only to administrators and owners of the database." => {
            "Para ver las columnas hay que restaurar la copia: queda como “{names}”, con los datos reales y abierta solo para administradores y dueños de la base."
        }
        "To share it" => "Para compartirla",
        "Try to drop it again." => "Intenta borrarla otra vez.",
        "Type the text." => "Escribe el texto.",
        "Until now there is only the temporary copy. When it starts, neither the backup nor the original database is touched." => {
            "Hasta ahora solo existe la copia temporal. Al empezar no se toca ni la copia de seguridad ni la base original."
        }
        "Up to {need} more are needed, by an estimate. This login can't see how much is free." => {
            "Hacen falta hasta {need} más, según un cálculo. Este inicio de sesión no puede ver cuánto hay libre."
        }
        "Up to {need} more are needed, by an estimate; there are {free} free." => {
            "Hacen falta hasta {need} más, según un cálculo; hay {free} libres."
        }
        "What changed" => "Qué se cambió",
        "What is done" => "Qué se hace",
        "What isn't copied, or not as it was. What reaches out of the database is left out unless you bring it in." => {
            "Lo que no se copia, o no como estaba. Lo que llega a otras bases queda fuera si no lo traes."
        }
        "What it seems" => "Qué parece",
        "What stayed as it was" => "Qué quedó igual",
        "What the server answered" => "Lo que respondió el servidor",
        "What the temporary copy takes comes back when it is dropped." => {
            "Lo que ocupa la copia temporal vuelve cuando se borra."
        }
        "What this doesn't guarantee" => "Lo que esto no garantiza",
        "What was checked" => "Comprobación",
        "What was found" => "Lo que se encontró",
        "What was found, and you let be:" => "Lo que se encontró y dejaste así:",
        "What was looked at" => "Lo que se revisó",
        "What was made can't be looked at from here." => {
            "Desde aquí no se puede mirar lo que se creó."
        }
        "Finished step" => "Hecho",
        "Begin it" => "Empezar",
        "Review it" => "Revisar",
        "When you go on" => "Al continuar",
        "When you stop it, you are asked what to do with what is left halfway." => {
            "Al detener se pregunta qué hacer con lo que quedó a medias."
        }
        "Where does the data come from?" => "¿De dónde salen los datos?",
        "Why it is asked again" => "Por qué se pregunta otra vez",
        "Why it is here" => "Por qué está aquí",
        "Without signs of personal data" => "Sin señales de datos personales",
        "You can go on working in other tabs. If you close the app, it stops." => {
            "Puedes seguir trabajando en otras pestañas. Si cierras la app, se detiene."
        }
        "You stopped it" => "Lo detuviste",
        "Your customers' data stay on the server until you drop it. When you connect again, the app reminds you." => {
            "Los datos de tus clientes quedan en el servidor hasta que la borres. Cuando vuelvas a conectarte, la app te lo recuerda."
        }
        "about {time} left" => "quedan unos {time}",
        "by its foreign key" => "por su clave foránea",
        "chosen by you" => "elegida por ti",
        "decided by {person}" => "decidida por {person}",
        "it is unique" => "es única",
        "not its type" => "no es su tipo",
        "proposed by the app and confirmed" => "propuesta por la app y confirmada",
        "the lists of invented values may take {need}" => "las equivalencias pueden ocupar {need}",
        "the lists of invented values may take {need} of the {free} free" => {
            "las equivalencias pueden ocupar {need} de los {free} libres"
        }
        "the server writes it" => "la escribe el servidor",
        "{count} more columns are called “{name}”." => {
            "Otras {count} columnas se llaman “{name}”."
        }
        "{count} of the {all} values looked at." => "{count} de los {all} valores revisados.",
        "{count} place" => "{count} lugar",
        "{count} places" => "{count} lugares",
        "{count} undecided" => "{count} sin decidir",
        "{count} undecided ones" => "{count} sin decidir",
        "{done} of {all} rows" => "{done} de {all} filas",
        "{done} of {all} tables" => "{done} de {all} tablas",
        "{done} of {all} tables were filled." => "Se llenaron {done} de {all} tablas.",
        "{names}, with the real data." => "{names}, con los datos reales.",
        "{rule} in that one too" => "{rule} también en esa",
        "{rule} in those {count} too" => "{rule} también en esas {count}",
        "{size} once restored" => "{size} una vez restaurada",
        "“{name}” is ready" => "“{name}” está lista",
        "… and {count} more ones, in the report" => "… y {count} más, en el informe",
        "… and {count} more, in the report" => "… y {count} más, en el informe",
        "stays" => "queda igual",
        "suggested" => "sugerida",
        "you" => "ti",
        "Anonymize a copy" => "Anonimizar una copia",
        "Anonymize a copy…" => "Anonimizar una copia…",
        "A temporary copy with the real data" => "Copia temporal con los datos reales",
        "an anonymized copy" => "una copia anonimizada",
        "{kind}?" => "¿{kind}?",
        "{done} of {all}" => "{done} de {all}",
        "There were matches: they are among what was found." => {
            "Hubo coincidencias: están en lo que se encontró."
        }
        "They are dropped at the end; if you cancel, you choose whether to drop them or to leave them. While they exist, they have real data: if the app closes suddenly, they stay on the server." => {
            "Se borran al terminar; si cancelas, eliges si borrarlas o dejarlas. Mientras existan, tienen datos reales: si la app se cierra de golpe, quedan en el servidor."
        }
        "It has the fixed texts you typed and the code of your database, with the real values that were found in it." => {
            "Tiene los textos fijos que escribiste y el código de tu base, con los valores reales que se encontraron en él."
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
        // Anonymizing: the check of each column, and what is kept of it.
        "It looks personal, or the app can't tell, and it keeps its real data." => {
            "Parece personal, o la app no puede saberlo, y queda con sus datos reales."
        }
        "Changed type" => "Cambió de tipo",
        "Forget the saved one" => "Olvidar la guardada",
        "It begins with the configuration saved on {date}" => {
            "Empieza con la configuración guardada el {date}"
        }
        "It can't be told" => "No se puede saber",
        "New one" => "Nueva",
        "New or changed" => "Nuevas o distintas",
        "Save this configuration" => "Guardar esta configuración",
        "Save this one over it" => "Guardar esta en su lugar",
        "Save what was decided" => "Guardar lo decidido",
        "Saved configuration" => "Configuración",
        "The app can't decide one of them: it doesn't see what it has inside, or it isn't sure. Check it to change it, or choose what is done. Nothing starts without your decision." => {
            "La app no puede decidir una: no ve qué tiene dentro, o no está segura. Márcala para que se cambie, o elige qué se hace. Nada empieza sin tu decisión."
        }
        "The app can't decide {count} of them: it doesn't see what they have inside, or it isn't sure. Check them to change them, or choose what is done. Nothing starts without your decision." => {
            "La app no puede decidir {count}: no ve qué tienen dentro, o no está segura. Márcalas para que se cambien, o elige qué se hace. Nada empieza sin tu decisión."
        }
        "The checked ones change, and the others go as they are to the new database." => {
            "Las marcadas se cambian, y las demás pasan tal cual a la base nueva."
        }
        "The configuration couldn't be saved on this computer." => {
            "No se pudo guardar la configuración en este equipo."
        }
        "The saved configuration can't be read, so it isn't used. You can save another one over it." => {
            "La configuración guardada no se puede leer, así que no se usa. Puedes guardar otra en su lugar."
        }
        "The saved configuration couldn't be taken out of this computer." => {
            "No se pudo borrar de este equipo la configuración guardada."
        }
        "The saved configuration didn't have these, or had them with another type: they come as the app proposes them, or undecided." => {
            "La configuración guardada no tenía estas columnas, o las tenía con otro tipo: vienen como las propone la app, o sin decidir."
        }
        "There is a configuration saved on {date}" => "Hay una configuración guardada el {date}",
        "Use the saved one" => "Usar la guardada",
        "Use what the app proposes" => "Usar lo que propone la app",
        "What is proposed comes from their name and from a sample of their rows. Uncheck the ones that have to stay as they are." => {
            "Lo propuesto sale de su nombre y de una muestra de sus filas. Desmarca las que tengan que quedar igual."
        }
        "You have decided all of them." => "Ya las decidiste todas.",
        "{count} column that looks personal, or that the app can't tell, stays with its real data." => {
            "{count} columna que parece personal, o que la app no puede saber, queda con sus datos reales."
        }
        "{count} columns that look personal, or that the app can't tell, stay with their real data." => {
            "{count} columnas que parecen personales, o que la app no puede saber, quedan con sus datos reales."
        }
        "{count} column that may be personal stays with its real data. The review asks for it again." => {
            "{count} columna que puede ser personal queda con sus datos reales. En Revisar se pregunta otra vez."
        }
        "{count} columns that may be personal stay with their real data. The review asks for them again." => {
            "{count} columnas que pueden ser personales quedan con sus datos reales. En Revisar se pregunta otra vez."
        }
        "{count} new column" => "{count} columna nueva",
        "{count} new columns" => "{count} columnas nuevas",
        "{count} that are gone" => "{count} que ya no están",
        "{count} that is gone" => "{count} que ya no está",
        "{count} that changed" => "{count} que cambió",
        "{count} that have changed" => "{count} que cambiaron",
        "without its fixed text, which has to be written again" => {
            "sin su texto fijo, que hay que volver a escribir"
        }
        "without its {count} fixed texts, which have to be written again" => {
            "sin sus {count} textos fijos, que hay que volver a escribir"
        }
        "For the next time with this database: names, types and what is done with each column. No value is saved, nor a fixed text." => {
            "Para la próxima vez con esta base: nombres, tipos y qué se hace con cada columna. No se guarda ningún valor, ni los textos fijos."
        }
        "Its fixed text isn't saved: write it again." => {
            "Su texto fijo no se guarda: escríbelo otra vez."
        }
        "Write its text" => "Falta su texto",
        "It goes with another now" => "Ahora sigue a otra",
        "The saved configuration isn't there any more." => "La configuración guardada ya no está.",
        _ => return None,
    })
}

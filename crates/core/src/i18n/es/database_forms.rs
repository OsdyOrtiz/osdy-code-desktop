//! Spanish text of the Database screen's forms.

pub(super) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        // Every form.
        "The script that will run" => "El script que se va a ejecutar",
        "Open in the editor" => "Abrir en el editor",
        "Done: the server ran the script." => "Listo: el servidor ejecutó el script.",
        "Stop the script and close?" => "¿Detener el script y cerrar?",
        "The password isn't in the script: type it in place of the asterisks before running it." => {
            "La contraseña no está en el script: escríbela en lugar de los asteriscos antes de ejecutarlo."
        }
        "The server didn't give what this form needs: {error}" => {
            "El servidor no entregó lo que este formulario necesita: {error}"
        }
        "The database may still accept only one connection. Run this on the server to open it to everyone again:" => {
            "Es posible que la base de datos siga aceptando una sola conexión. Ejecuta esto en el servidor para volver a abrirla a todos:"
        }
        "Server default" => "Predeterminado del servidor",
        "Full" => "Completa",
        // What is missing.
        "Type the name." => "Escribe el nombre.",
        "Choose the database." => "Elige la base de datos.",
        "Choose the schema." => "Elige el esquema.",
        "Type the file's path on the server." => "Escribe la ruta del archivo en el servidor.",
        "Choose which of the file's backups to restore." => {
            "Elige cuál de las copias de seguridad del archivo se restaura."
        }
        "A collation only has letters, digits and underscores." => {
            "Una intercalación solo tiene letras, dígitos y guiones bajos."
        }
        "Choose the login." => "Elige el inicio de sesión.",
        "Choose who the permissions are for." => "Elige para quién son los permisos.",
        "Change at least one permission." => "Cambia al menos un permiso.",
        "The two passwords aren't the same." => "Las dos contraseñas no coinciden.",
        // Creating a database.
        "Create a database" => "Crear una base de datos",
        "Collation" => "Intercalación",
        "Optional: the server's default" => "Opcional: la predeterminada del servidor",
        "Recovery model" => "Modelo de recuperación",
        "Simple" => "Simple",
        "Bulk-logged" => "Registro masivo",
        // Backing up.
        "Back up “{name}”" => "Copia de seguridad de “{name}”",
        "Kind" => "Tipo",
        "Differential" => "Diferencial",
        "Log" => "Registro",
        "The path is on the server's disk, not on this computer. A file that already exists keeps its backups and gets one more." => {
            "La ruta está en el disco del servidor, no en este equipo. Un archivo que ya existe conserva sus copias de seguridad y recibe una más."
        }
        "Copy only: the scheduled backups go on as if it hadn't been made" => {
            "Solo copia: las copias de seguridad programadas siguen como si esta no se hubiera hecho"
        }
        "Compress it" => "Comprimirla",
        // Restoring.
        "Restore “{name}”" => "Restaurar “{name}”",
        "Restore a database" => "Restaurar una base de datos",
        "Backup file" => "Archivo de la copia de seguridad",
        "The path is on the server's disk, not on this computer." => {
            "La ruta está en el disco del servidor, no en este equipo."
        }
        "Read the file" => "Leer el archivo",
        "Read the file to choose one of its backups." => {
            "Lee el archivo para elegir una de sus copias de seguridad."
        }
        "Reading the file…" => "Leyendo el archivo…",
        "Reading the backup's files…" => "Leyendo los archivos de la copia de seguridad…",
        "Reading the server's databases…" => "Leyendo las bases de datos del servidor…",
        "Backup in the file" => "Copia de seguridad del archivo",
        "Choose a backup" => "Elegir una copia de seguridad",
        "The file has no complete full backup to restore." => {
            "El archivo no tiene ninguna copia de seguridad completa y terminada que se pueda restaurar."
        }
        "The file has other backups that aren't offered: a differential or log one only adds to a full one restored just before, and one that didn't finish can't be used." => {
            "El archivo tiene otras copias de seguridad que no se ofrecen: una diferencial o de registro solo se suma a una completa restaurada justo antes, y una que no terminó no se puede usar."
        }
        "Restore as" => "Restaurar como",
        "Where its files go, on the server" => "Dónde van sus archivos, en el servidor",
        "“{name}” already exists: the restore deletes everything it holds now and puts the backup in its place. There is no undo." => {
            "“{name}” ya existe: la restauración elimina todo lo que contiene ahora y pone la copia de seguridad en su lugar. No se puede deshacer."
        }
        "Close its connections first: whoever is using it is cut off" => {
            "Cerrar antes sus conexiones: se desconecta a quien la esté usando"
        }
        "Type the database's name to confirm" => {
            "Escribe el nombre de la base de datos para confirmar"
        }
        "Type “{name}” to confirm that it is replaced." => {
            "Escribe “{name}” para confirmar que se reemplaza."
        }
        "Stopped halfway, “{name}” may stay in the “restoring” state: nobody can use it until another restore finishes or it is deleted." => {
            "Si se interrumpe a medias, “{name}” puede quedar en estado “restaurando”: nadie podrá usarla hasta que termine otra restauración o se elimine."
        }
        // Logins.
        "Create a login" => "Crear un inicio de sesión",
        "Login “{name}”" => "Inicio de sesión “{name}”",
        "Login" => "Inicio de sesión",
        "As DOMAIN\\user, or DOMAIN\\group." => "Como DOMINIO\\usuario o DOMINIO\\grupo.",
        "Password again" => "Repite la contraseña",
        "Enforce the server's password policy" => {
            "Aplicar la directiva de contraseñas del servidor"
        }
        "Must change the password at the next sign-in" => {
            "Debe cambiar la contraseña la próxima vez que inicie sesión"
        }
        "Default database" => "Base de datos predeterminada",
        "Server roles" => "Roles del servidor",
        "Access" => "Acceso",
        "Enable" => "Habilitar",
        "Disable" => "Deshabilitar",
        "Choose whether the login can sign in." => "Elige si se puede usar para entrar o no.",
        "Unlock it too, if failed sign-ins locked it" => {
            "Desbloquearlo también, si se bloqueó por intentos fallidos"
        }
        "Reading the current roles…" => "Leyendo los roles actuales…",
        "Check or uncheck a role to change it." => "Marca o desmarca un rol para cambiarlo.",
        // Users.
        "Create a user in “{name}”" => "Crear un usuario en “{name}”",
        "User “{user}” in “{name}”" => "Usuario “{user}” en “{name}”",
        "Choose a login" => "Elegir un inicio de sesión",
        "User name" => "Nombre de usuario",
        "Default schema" => "Esquema predeterminado",
        "Database roles" => "Roles de la base de datos",
        // Permissions.
        "Permissions on the server" => "Permisos en el servidor",
        "Permissions on the database “{name}”" => "Permisos en la base de datos “{name}”",
        "Permissions on the schema “{name}”" => "Permisos en el esquema “{name}”",
        "Permissions on “{name}”" => "Permisos en “{name}”",
        "User or role" => "Usuario o rol",
        "Reading the current permissions…" => "Leyendo los permisos actuales…",
        "Granted" => "Concedido",
        "Granted, can grant it" => "Concedido, puede concederlo",
        "Denied" => "Denegado",
        "Unchanged" => "Sin cambios",
        "Grant" => "Conceder",
        "Grant with grant option" => "Conceder y permitir concederlo",
        "Only what was given to it directly, not what it has through a role." => {
            "Solo lo que se le dio directamente, no lo que tiene a través de un rol."
        }
        // Writing the changes of a grid.
        "Write the changes to {table}" => "Escribir los cambios en {table}",
        "The changes are written." => "Los cambios están escritos.",
        "It isn't known whether it was written: refresh the grid to see what the server has." => {
            "No se sabe si se escribió: actualiza la cuadrícula para ver lo que tiene el servidor."
        }
        "Rows changed: {changed} · deleted: {deleted} · added: {added}. All of it is written, or nothing." => {
            "Filas cambiadas: {changed} · eliminadas: {deleted} · agregadas: {added}. Se escribe todo o nada."
        }
        "The script can't run here." => "El script no se puede ejecutar aquí.",
        "The connection was lost before the server said whether it was written." => {
            "Se perdió la conexión antes de que el servidor dijera si se escribió."
        }
        // Taking a database offline.
        "Take “{name}” offline" => "Poner “{name}” fuera de línea",
        "Bring “{name}” online" => "Poner “{name}” en línea",
        "Nobody else is connected to it, nor using it from another database, right now." => {
            "Ahora mismo no hay nadie más conectado a ella, ni que la use desde otra base de datos."
        }
        "from another database" => "desde otra base de datos",
        "No other connection is in sight." => "No se ve ninguna otra conexión.",
        "{count} other connection is using it:" => "{count} conexión más la está usando:",
        "{count} other connections are using it:" => "{count} conexiones más la están usando:",
        "At least {count} other connection is using it:" => {
            "Al menos {count} conexión más la está usando:"
        }
        "At least {count} other connections are using it:" => {
            "Al menos {count} conexiones más la están usando:"
        }
        "This login can't see everyone's connections, so there may be more." => {
            "Este inicio de sesión no puede ver las conexiones de todos, así que puede haber más."
        }
        "Of this window, also: {names}." => "De esta ventana, también: {names}.",
        "It opens again to everyone who can use it." => {
            "Vuelve a abrirse para todos los que pueden usarla."
        }
        "Finding out who is using it…" => "Averiguando quién la está usando…",
        "All of them are cut off, this window's too and the ones that use it from another database, and what they haven't committed is undone." => {
            "Se desconecta a todos, también a esta ventana y a quienes la usan desde otra base de datos, y se deshace lo que no hayan confirmado."
        }
        "While someone is using it the script fails at once and changes nothing." => {
            "Mientras alguien la use, el script falla de inmediato y no cambia nada."
        }
        "Nobody can use it until it is brought online again. Its files stay as they are." => {
            "Nadie podrá usarla hasta ponerla otra vez en línea. Sus archivos quedan como están."
        }
        "Close its connections" => "Cerrar sus conexiones",
        "This server's edition of SQL Server can't make compressed backups. It can restore them." => {
            "La edición de SQL Server de este servidor no puede hacer copias comprimidas. Sí puede restaurarlas."
        }
        _ => return None,
    })
}

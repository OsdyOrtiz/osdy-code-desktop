//! Spanish text of the Database screen's design of a table, and of its search
//! in the code.

pub(super) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        // The tab.
        "Design…" => "Diseño…",
        "Design · {table}" => "Diseño · {table}",
        "Reading the table's design…" => "Leyendo el diseño de la tabla…",
        "The table's design couldn't be read." => "No se pudo leer el diseño de la tabla.",
        "The server doesn't show the whole table: it may be gone or have another name, or this login may not see its definition." => {
            "El servidor no muestra la tabla completa: puede que ya no exista o tenga otro nombre, o que este inicio de sesión no pueda ver su definición."
        }
        "The design couldn't be read again: {error}" => {
            "No se pudo volver a leer el diseño: {error}"
        }
        "Nothing changes in the table until you review the changes and run their script." => {
            "Nada cambia en la tabla hasta que revises los cambios y ejecutes su script."
        }
        "Add column" => "Agregar columna",
        "Read the design again" => "Volver a leer el diseño",
        "Read the design again?" => "¿Volver a leer el diseño?",
        "Read it again" => "Volver a leer",
        "If the table isn't as it was, the changes that aren't made are lost." => {
            "Si la tabla ya no está como estaba, se pierden los cambios sin hacer."
        }
        "The changes to the design of a table that aren't made are lost." => {
            "Se pierden los cambios sin hacer en el diseño de una tabla."
        }
        "Close the design?" => "¿Cerrar el diseño?",
        "Column" => "Columna",
        "Type" => "Tipo",
        "Default value" => "Predeterminado",
        "without a name" => "sin nombre",
        "the new column" => "la columna nueva",
        "New column" => "Columna nueva",
        "This column is dropped" => "Esta columna se elimina",
        "Changed column" => "Columna cambiada",
        "Drop this column" => "Eliminar esta columna",
        "Undo the changes of this column" => "Deshacer los cambios de esta columna",
        "Undo the table's new name" => "Deshacer el nombre nuevo de la tabla",
        "Before: {value}" => "Antes: {value}",
        "In the primary key" => "En la clave primaria",
        "Identity: starts at {seed} and goes by {step}" => {
            "Identidad: empieza en {seed} y avanza de {step} en {step}"
        }
        "Calculated: {definition}" => "Calculada: {definition}",
        "Calculated" => "Calculada",
        "What depends on {column}" => "Qué depende de {column}",
        // What depends on a column.
        "foreign key" => "clave externa",
        "check" => "restricción CHECK",
        "statistics" => "estadísticas",
        "index" => "índice",
        "unique constraint" => "restricción única",
        "primary key" => "clave primaria",
        "foreign key of another table" => "clave externa de otra tabla",
        "computed column" => "columna calculada",
        "object with SCHEMABINDING" => "objeto con SCHEMABINDING",
        "special index" => "índice especial",
        "full-text index" => "índice de texto completo",
        "partition scheme" => "esquema de partición",
        "replication or change tracking" => "replicación o seguimiento de cambios",
        // Tables that aren't changed.
        "This table keeps its past rows in another one (system-versioned): its design isn't changed here." => {
            "Esta tabla guarda sus filas pasadas en otra (versionada por el sistema): su diseño no se cambia aquí."
        }
        "This table keeps the past rows of another one: its design isn't changed here." => {
            "Esta tabla guarda las filas pasadas de otra: su diseño no se cambia aquí."
        }
        "This table lives in memory: its design isn't changed here." => {
            "Esta tabla vive en memoria: su diseño no se cambia aquí."
        }
        "This table's data is outside the database: its design isn't changed here." => {
            "Los datos de esta tabla están fuera de la base: su diseño no se cambia aquí."
        }
        "This table is part of a ledger: its design isn't changed here." => {
            "Esta tabla es parte de un libro de contabilidad (ledger): su diseño no se cambia aquí."
        }
        "This table is part of a graph: its design isn't changed here." => {
            "Esta tabla es parte de un grafo: su diseño no se cambia aquí."
        }
        "This is a FileTable: its design isn't changed here." => {
            "Esta es una FileTable: su diseño no se cambia aquí."
        }
        "The table is published by replication, which needs its name." => {
            "La tabla está publicada por replicación, que necesita su nombre."
        }
        "Change data capture follows the table by its name." => {
            "La captura de datos modificados sigue a la tabla por su nombre."
        }
        "Change tracking follows this table." => "El seguimiento de cambios sigue a esta tabla.",
        // Why a column isn't changed.
        "{column} is calculated from other columns." => {
            "{column} se calcula a partir de otras columnas."
        }
        "The server writes {column} by itself (rowversion)." => {
            "El servidor escribe {column} por su cuenta (rowversion)."
        }
        "{column} is the table's ROWGUIDCOL, which isn't changed here." => {
            "{column} es la ROWGUIDCOL de la tabla, que no se cambia aquí."
        }
        "{column} is a sparse column, which isn't changed here." => {
            "{column} es una columna dispersa (SPARSE), que no se cambia aquí."
        }
        "{column} is kept in files (FILESTREAM), which isn't changed here." => {
            "{column} se guarda en archivos (FILESTREAM), y eso no se cambia aquí."
        }
        "{column} is XML with a schema collection, which the change would lose." => {
            "{column} es XML con una colección de esquemas, que el cambio perdería."
        }
        "{column} has an old rule (sp_bindrule), which isn't changed here." => {
            "{column} tiene una regla antigua (sp_bindrule), que no se cambia aquí."
        }
        "{column} is masked, and the change could take its mask away." => {
            "{column} está enmascarada, y el cambio podría quitarle la máscara."
        }
        "{column} is encrypted, which isn't changed here." => {
            "{column} está cifrada, y eso no se cambia aquí."
        }
        "The server writes {column} by itself, as one of its periods." => {
            "El servidor escribe {column} por su cuenta, como parte de un período."
        }
        "{column} has a type this screen doesn't know how to change." => {
            "{column} tiene un tipo que esta pantalla no sabe cambiar."
        }
        "The server only lets {column} become the (max) version of its type." => {
            "El servidor solo deja pasar {column} a la versión (max) de su tipo."
        }
        "{column} is an identity: it takes neither NULL, a default nor a type with decimals." => {
            "{column} es una identidad: no admite NULL, ni valor predeterminado, ni un tipo con decimales."
        }
        "{column} is in the primary key, which can't have NULL." => {
            "{column} está en la clave primaria, que no puede tener NULL."
        }
        "The default of {column} is an old one or isn't visible to this login, so it couldn't be put back." => {
            "El valor predeterminado de {column} es de los antiguos o este inicio de sesión no lo ve, así que no se podría volver a poner."
        }
        "The table is published by replication or change data capture, which need {column} as it is." => {
            "La tabla está en replicación o en captura de datos modificados, que necesitan {column} como está."
        }
        "{column}: the server doesn't turn a {from} into a {to}." => {
            "{column}: el servidor no convierte {from} en {to}."
        }
        "These depend on {column} and would have to go or couldn't be put back: {list}." => {
            "Esto depende de {column}, y habría que quitarlo o no se podría volver a poner: {list}."
        }
        "These need the table's name: {list}." => "Esto necesita el nombre de la tabla: {list}.",
        "{column} doesn't take NULL and the table has about {rows} rows: it needs a default to give them." => {
            "{column} no admite NULL y la tabla tiene unas {rows} filas: necesita un valor predeterminado para darles."
        }
        "{column} doesn't take NULL and the table may have rows: it needs a default to give them." => {
            "{column} no admite NULL y puede que la tabla tenga filas: necesita un valor predeterminado para darles."
        }
        // What the changes can cause.
        "Everything {column} holds is deleted. There is no undo." => {
            "Se borra todo lo que {column} guarda. No se puede deshacer."
        }
        "{column} is dropped. It was calculated, so no data goes with it." => {
            "Se elimina {column}. Se calculaba, así que con ella no se va ningún dato."
        }
        "{column}, from {from} to {to}: the server may keep something other than what was there, rounded or without a part, and says nothing." => {
            "{column}, de {from} a {to}: el servidor puede guardar algo distinto de lo que había, redondeado o sin una parte, y no avisa."
        }
        "{column}, from {from} to {to}: with one value that doesn't fit, the server refuses and nothing changes." => {
            "{column}, de {from} a {to}: con un solo valor que no quepa, el servidor se niega y no cambia nada."
        }
        "{column}: dates written as text are read in the order of the login's language: 03/04 can be two dates." => {
            "{column}: las fechas escritas como texto se leen en el orden del idioma del inicio de sesión: 03/04 puede ser dos fechas."
        }
        "{column} becomes {to}: the procedures, views, reports and applications that say the old name break. None of them is changed." => {
            "{column} pasa a llamarse {to}: los procedimientos, vistas, informes y aplicaciones que usan el nombre anterior dejan de funcionar. No se cambia ninguno."
        }
        "The table becomes {to}: the procedures, views, reports and applications that say the old name break. None of them is changed." => {
            "La tabla pasa a llamarse {to}: los procedimientos, vistas, informes y aplicaciones que usan el nombre anterior dejan de funcionar. No se cambia ninguno."
        }
        "{column} stops taking NULL: with one row that has it, the server refuses and nothing changes." => {
            "{column} deja de admitir NULL: con una sola fila que lo tenga, el servidor se niega y no cambia nada."
        }
        "The rows with NULL in {column} get {value}, and then nobody can tell which they were. The table's UPDATE triggers run." => {
            "Las filas con NULL en {column} reciben {value}, y después no se puede saber cuáles eran. Se ejecutan los triggers de UPDATE de la tabla."
        }
        "{column} is left without a default: an INSERT that doesn't give it leaves NULL." => {
            "{column} queda sin valor predeterminado: un INSERT que no la incluya deja NULL."
        }
        "{column} is left without a default: an INSERT that doesn't give it fails." => {
            "{column} queda sin valor predeterminado: un INSERT que no la incluya falla."
        }
        "The default of {column} is only for the rows added from now on." => {
            "El valor predeterminado de {column} es solo para las filas que se agreguen desde ahora."
        }
        "Taken away and made again, which reads the table: {list}." => {
            "Se quita y se vuelve a crear, lo que lee la tabla: {list}."
        }
        "Change data capture goes on with the old design until it is set up again." => {
            "La captura de datos modificados sigue con el diseño anterior hasta que se configure otra vez."
        }
        "The change also reaches the replication's subscribers." => {
            "El cambio también llega a los suscriptores de la replicación."
        }
        "Only the definition changes, at once." => "Solo cambia la definición, al instante.",
        "The server reads every row." => "El servidor lee todas las filas.",
        "The server may write every row again." => {
            "Puede que el servidor vuelva a escribir todas las filas."
        }
        "The server writes every row again, and the transaction log grows with it." => {
            "El servidor vuelve a escribir todas las filas, y el registro de transacciones crece con ello."
        }
        "Nobody else can use the table until it ends." => {
            "Nadie más puede usar la tabla hasta que termine."
        }
        "It has about {rows} rows." => "Tiene unas {rows} filas.",
        "It has about {rows} rows and takes {size}." => "Tiene unas {rows} filas y ocupa {size}.",
        // Types.
        "{column}: the server has no such type, and neither does the database." => {
            "{column}: ese tipo no existe en el servidor ni en la base de datos."
        }
        "{column}: this type needs its length, as in nvarchar(50). Without one it would be a single character." => {
            "{column}: este tipo necesita su longitud, como en nvarchar(50). Sin ella sería de un solo carácter."
        }
        "{column}: its length goes from 1 to {most}, or is max." => {
            "{column}: su longitud va de 1 a {most}, o es max."
        }
        "{column}: its length goes from 1 to {most}." => "{column}: su longitud va de 1 a {most}.",
        "{column}: it takes from 1 to 38 digits, and no more decimals than that, as in decimal(10,2)." => {
            "{column}: admite de 1 a 38 dígitos, y no más decimales que dígitos, como en decimal(10,2)."
        }
        "{column}: it takes from 0 to 7 decimals in its seconds." => {
            "{column}: admite de 0 a 7 decimales en los segundos."
        }
        "{column}: this type takes nothing in parentheses." => {
            "{column}: este tipo no lleva nada entre paréntesis."
        }
        // What stops the review.
        "The changes aren't of this design. Read it again." => {
            "Los cambios no son de este diseño. Vuelve a leerlo."
        }
        "It needs a name." => "Necesita un nombre.",
        "A name has 128 characters at most." => "Un nombre tiene 128 caracteres como máximo.",
        "The name has a character that a script can't carry." => {
            "El nombre tiene un carácter que un script no puede llevar."
        }
        "Another column has that name." => "Otra columna tiene ese nombre.",
        "Type a default, or leave it without one." => {
            "Escribe un valor predeterminado, o déjala sin él."
        }
        "The default isn't one value: check its quotes and parentheses, without comments, “;” or GO." => {
            "El valor predeterminado no es un solo valor: revisa sus comillas y paréntesis, sin comentarios, «;» ni GO."
        }
        "It needs a default to give to the rows with NULL." => {
            "Necesita un valor predeterminado para dárselo a las filas con NULL."
        }
        "A table keeps at least one of the columns it has." => {
            "Una tabla conserva al menos una de las columnas que tiene."
        }
        // How it ended.
        "The changes are made. This is still the design from before." => {
            "Los cambios están hechos. Este es todavía el diseño de antes."
        }
        "Nothing was changed in the table. The changes are still here." => {
            "No se cambió nada en la tabla. Los cambios siguen aquí."
        }
        "It isn't known whether the changes were made. Read the design again to see what the server has." => {
            "No se sabe si los cambios se hicieron. Vuelve a leer el diseño para ver lo que tiene el servidor."
        }
        "It isn't known whether the changes were made: read the design again to see what the server has." => {
            "No se sabe si los cambios se hicieron: vuelve a leer el diseño para ver lo que tiene el servidor."
        }
        // The review.
        "Change the design of {table}" => "Cambiar el diseño de {table}",
        "Columns changed: {changed} · dropped: {dropped} · added: {added}. All of it is done, or nothing." => {
            "Columnas cambiadas: {changed} · eliminadas: {dropped} · agregadas: {added}. Se hace todo, o nada."
        }
        "It can't be done" => "No se puede hacer",
        "Data is lost" => "Se pierden datos",
        "It is because of {columns}." => "Es por {columns}.",
        "Leave room for at least {longest}, or shorten those values first." => {
            "Deja lugar para al menos {longest}, o acorta antes esos valores."
        }
        "Correct those values first, or choose another type." => {
            "Corrige antes esos valores, o elige otro tipo."
        }
        "Careful" => "Cuidado",
        "Good to know" => "Para tener en cuenta",
        "Looking at the table's data…" => "Revisando los datos de la tabla…",
        "Stop looking" => "Dejar de revisar",
        "The changes are made." => "Los cambios están hechos.",
        "There is no script while something can't be done. Close and take that change back." => {
            "No hay script mientras algo no se pueda hacer. Cierra y deshaz ese cambio."
        }
        "The changes can't be made as they are. Close and check them." => {
            "Los cambios no se pueden hacer como están. Cierra y revísalos."
        }
        "Wait for the data to be looked at, or stop looking." => {
            "Espera a que se revisen los datos, o deja de revisar."
        }
        "Type “{name}” to confirm that its data is lost." => {
            "Escribe «{name}» para confirmar que se pierden datos."
        }
        "Type the table's name to confirm" => "Escribe el nombre de la tabla para confirmar",
        "Give {value} to the rows with NULL" => "Dar {value} a las filas con NULL",
        "Give the column a default to be able to put it in those rows." => {
            "Dale un valor predeterminado a la columna para poder ponerlo en esas filas."
        }
        "The server answered something else." => "El servidor respondió otra cosa.",
        // What was looked for in the data.
        "{column}, rows with NULL" => "{column}, filas con NULL",
        "{column}, values longer than {limit} characters" => {
            "{column}, valores de más de {limit} caracteres"
        }
        "{column}, values longer than {limit} bytes" => "{column}, valores de más de {limit} bytes",
        "{column}, values that aren't a {type}" => "{column}, valores que no son {type}",
        "{column}, values that change as a {type}" => "{column}, valores que cambian al ser {type}",
        "{column}, empty texts" => "{column}, textos vacíos",
        "{what}: it couldn't be checked, so it isn't known. {error}" => {
            "{what}: no se pudo revisar, así que no se sabe. {error}"
        }
        "{what}: it wasn't checked, so it isn't known." => {
            "{what}: no se revisó, así que no se sabe."
        }
        "{column}: {count} row has NULL." => "{column}: {count} fila tiene NULL.",
        "{column}: {count} rows have NULL." => "{column}: {count} filas tienen NULL.",
        "{column}: no row had NULL when it was checked." => {
            "{column}: al revisar, ninguna fila tenía NULL."
        }
        "{column}: {count} value is longer than {limit} characters; it has {longest}." => {
            "{column}: {count} valor pasa de {limit} caracteres; tiene {longest}."
        }
        "{column}: {count} values are longer than {limit} characters; the longest has {longest}." => {
            "{column}: {count} valores pasan de {limit} caracteres; el más largo tiene {longest}."
        }
        "{column}: no value was longer than {limit} characters when it was checked." => {
            "{column}: al revisar, ningún valor pasaba de {limit} caracteres."
        }
        "{column}: {count} value is longer than {limit} bytes; it has {longest}." => {
            "{column}: {count} valor pasa de {limit} bytes; tiene {longest}."
        }
        "{column}: {count} values are longer than {limit} bytes; the longest has {longest}." => {
            "{column}: {count} valores pasan de {limit} bytes; el más largo tiene {longest}."
        }
        "{column}: no value was longer than {limit} bytes when it was checked." => {
            "{column}: al revisar, ningún valor pasaba de {limit} bytes."
        }
        "{column}: {count} value can't be a {type}." => {
            "{column}: {count} valor no puede ser {type}."
        }
        "{column}: {count} values can't be a {type}." => {
            "{column}: {count} valores no pueden ser {type}."
        }
        "{column}: every value could be a {type} when it was checked." => {
            "{column}: al revisar, todos los valores podían ser {type}."
        }
        "{column}: {count} value would be kept as something else in a {type}, and what it was is lost." => {
            "{column}: {count} valor se guardaría distinto en {type}, y se pierde lo que era."
        }
        "{column}: {count} values would be kept as something else in a {type}, and what they were is lost." => {
            "{column}: {count} valores se guardarían distintos en {type}, y se pierde lo que eran."
        }
        "{column}: every value stayed the same as a {type} when it was checked." => {
            "{column}: al revisar, todos los valores quedaban igual en {type}."
        }
        "{column}: {count} empty text would become 0 or 1900-01-01." => {
            "{column}: {count} texto vacío pasaría a ser 0 o 1900-01-01."
        }
        "{column}: {count} empty texts would become 0 or 1900-01-01." => {
            "{column}: {count} textos vacíos pasarían a ser 0 o 1900-01-01."
        }
        "{column}: there were no empty texts when it was checked." => {
            "{column}: al revisar, no había textos vacíos."
        }
        "{column}: nothing found" => "{column}: no se encontró nada",
        "As it is, the server will refuse it, and nothing will be written" => {
            "Así como está, el servidor lo va a rechazar, y no se escribirá nada"
        }
        "Only the first {rows} rows were looked at: there can be more in the rest." => {
            "Solo se revisaron las primeras {rows} filas: puede haber más en el resto."
        }
        // The search.
        "Search where it is used" => "Buscar dónde se usa",
        "Search in the code…" => "Buscar en el código…",
        "Search in the code" => "Buscar en el código",
        "Search in names and code" => "Buscar en nombres y código",
        "Searches the names of objects, columns and parameters, and the code of procedures, views, functions and triggers. The text is taken as it is, without wildcards." => {
            "Busca en los nombres de objetos, columnas y parámetros, y en el código de procedimientos, vistas, funciones y triggers. El texto se toma tal cual, sin comodines."
        }
        "The search was stopped. Press Enter to search again." => {
            "Se detuvo la búsqueda. Pulsa Enter para volver a buscar."
        }
        "The search took too long and was stopped: not everything was looked at. Press Enter to search again." => {
            "La búsqueda tardó demasiado y se detuvo: no se miró todo. Pulsa Enter para volver a buscar."
        }
        "The code took too long to read: someone may be changing it. Try again." => {
            "El código tardó demasiado en leerse: puede que alguien lo esté cambiando. Inténtalo de nuevo."
        }
        "The code changed since the search, and what you looked for isn't in it any more: it is open at its start." => {
            "El código cambió desde la búsqueda y lo que buscaste ya no está: se abrió por el principio."
        }
        "{column}: every value is filled with spaces up to the length of {to}." => {
            "{column}: cada valor se rellena con espacios hasta la longitud de {to}."
        }
        "The search failed. Press Enter to search again." => {
            "La búsqueda falló. Pulsa Enter para volver a buscar."
        }
        "Nothing in {database} has “{text}”." => "Nada en {database} contiene «{text}».",
        "{count} definition wasn't searched: it is encrypted or this login can't read it." => {
            "En {count} definición no se buscó: está cifrada o este inicio de sesión no puede leerla."
        }
        "{count} definitions weren't searched: they are encrypted or this login can't read them." => {
            "En {count} definiciones no se buscó: están cifradas o este inicio de sesión no puede leerlas."
        }
        "{count} match" => "{count} coincidencia",
        "{count} matches" => "{count} coincidencias",
        "in {count} object" => "en {count} objeto",
        "in {count} objects" => "en {count} objetos",
        "There are more than {count}: these are the first ones. Type more to narrow it down." => {
            "Hay más de {count}: estas son las primeras. Escribe más para acotar."
        }
        "column" => "columna",
        "parameter" => "parámetro",
        "trigger" => "trigger",
        "in its definition" => "en su definición",
        "The server found it in the code." => "El servidor lo encontró en el código.",
        "{count} more line" => "{count} línea más",
        "It is very long: there may be more after what was read." => {
            "Es muy largo: puede haber más después de lo leído."
        }
        // Quitting.
        "Changes to the design of {count} table that aren't made are lost." => {
            "Se pierden los cambios sin hacer en el diseño de {count} tabla."
        }
        "Changes to the design of {count} tables that aren't made are lost." => {
            "Se pierden los cambios sin hacer en el diseño de {count} tablas."
        }
        _ => return None,
    })
}

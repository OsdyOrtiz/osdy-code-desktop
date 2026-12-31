//! Spanish text of the forms that generate scripts and import data.

pub(super) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        // Every one of these forms.
        "Connect to a server first." => "Conéctate primero a un servidor.",
        "This can't be done here." => "Esto no se puede hacer aquí.",
        "The server's list is too long to read." => {
            "La lista del servidor es demasiado larga para leerla."
        }
        "line {line}" => "línea {line}",
        "Generate scripts…" => "Generar scripts…",
        "Import data…" => "Importar datos…",
        // Generating scripts: the objects.
        "Generate scripts of “{name}”" => "Generar scripts de “{name}”",
        "Search objects" => "Buscar objetos",
        "{chosen} of {count} chosen" => "{chosen} de {count} elegidos",
        "Select none" => "Ninguno",
        "Reading the database's objects…" => "Leyendo los objetos de la base de datos…",
        "This database has nothing to script." => {
            "Esta base de datos no tiene nada de lo que generar scripts."
        }
        "Nothing matches." => "Nada coincide.",
        // What, and where to.
        "What to script" => "Qué incluir",
        "Structure" => "Estructura",
        "Data" => "Datos",
        "Structure and data" => "Estructura y datos",
        "Where to" => "Dónde",
        "A file" => "Un archivo",
        "The editor" => "El editor",
        "The clipboard" => "El portapapeles",
        "Say its database (USE): the script runs only there" => {
            "Indicar su base de datos (USE): el script solo se ejecuta ahí"
        }
        "Drop first what has the same names where it runs, with its rows" => {
            "Eliminar antes lo que tenga los mismos nombres donde se ejecute, con sus filas"
        }
        "The file will have the tables' real data, with any password or personal data in them." => {
            "El archivo tendrá los datos reales de las tablas, con las contraseñas o los datos personales que contengan."
        }
        "The editor will have the tables' real data, with any password or personal data in them, and the assistant can read what is in the editor." => {
            "El editor tendrá los datos reales de las tablas, con las contraseñas o los datos personales que contengan, y el asistente puede leer lo que hay en el editor."
        }
        "The clipboard will have the tables' real data, with any password or personal data in them." => {
            "El portapapeles tendrá los datos reales de las tablas, con las contraseñas o los datos personales que contengan."
        }
        "Choose at least one object." => "Elige al menos un objeto.",
        "Only tables have data: choose at least one." => {
            "Solo las tablas tienen datos: elige al menos una."
        }
        "The server didn't say how large these tables are: writing them can take long." => {
            "El servidor no indicó el tamaño de estas tablas: escribirlas puede tardar."
        }
        "These tables have about {rows} and take {size} on the server: writing them can take long, and the file can be larger." => {
            "Estas tablas tienen unas {rows} y ocupan {size} en el servidor: escribirlas puede tardar, y el archivo puede ser más grande."
        }
        "Write a large script?" => "¿Escribir un script grande?",
        "Write it" => "Escribirlo",
        // While it is written, and its end.
        "Writing the script…" => "Escribiendo el script…",
        "Tables done: {done} of {count}" => "Tablas listas: {done} de {count}",
        "What is written so far is removed." => "Se elimina lo que se haya escrito hasta ahora.",
        "The script is whole in {path}" => "El script está completo en {path}",
        "The whole script is in the clipboard." => "El script completo está en el portapapeles.",
        "The whole script is in the editor." => "El script completo está en el editor.",
        "The script in {path} isn't whole: it doesn't have all the real data of {tables}" => {
            "El script de {path} no está completo: le faltan datos reales de {tables}"
        }
        "The script in the clipboard isn't whole: it doesn't have all the real data of {tables}" => {
            "El script del portapapeles no está completo: le faltan datos reales de {tables}"
        }
        "The script in the editor isn't whole: it doesn't have all the real data of {tables}" => {
            "El script del editor no está completo: le faltan datos reales de {tables}"
        }
        "The script in {path} isn't whole: it lacks all or part of {tables}" => {
            "El script de {path} no está completo: le falta todo o parte de {tables}"
        }
        "The script in the clipboard isn't whole: it lacks all or part of {tables}" => {
            "El script del portapapeles no está completo: le falta todo o parte de {tables}"
        }
        "The script in the editor isn't whole: it lacks all or part of {tables}" => {
            "El script del editor no está completo: le falta todo o parte de {tables}"
        }
        "Not dropped first, as the script couldn't give them back: {names}" => {
            "No se eliminan primero, porque el script no podría devolverlos: {names}"
        }
        "Not in the script ({count}), as its comments say:" => {
            "Fuera del script ({count}), como dicen sus comentarios:"
        }
        "Rows written, all that the server sent: {rows}" => {
            "Filas escritas, todas las que envió el servidor: {rows}"
        }
        "This login can't read under the mask of these columns, so the script has the mask and not the real value:" => {
            "Este inicio de sesión no puede leer bajo la máscara de estas columnas, así que el script tiene la máscara y no el valor real:"
        }
        "The data of {name}: this login only reads the mask of {columns}, not the real values" => {
            "Los datos de {name}: este inicio de sesión solo lee la máscara de {columns}, no los valores reales"
        }
        "The data of {name}: a security policy may hide some of its rows" => {
            "Los datos de {name}: una directiva de seguridad puede ocultar algunas de sus filas"
        }
        "The data of {name}: without VIEW DEFINITION in the database, it isn't known whether a security policy hides rows" => {
            "Los datos de {name}: sin VIEW DEFINITION en la base de datos, no se sabe si una directiva de seguridad oculta filas"
        }
        "{name}: only the data was asked for" => "{name}: solo se pidieron los datos",
        "{name}: this kind of object isn't scripted" => {
            "{name}: no se escribe el script de este tipo de objeto"
        }
        "{name}: encrypted, or this login may not see its definition" => {
            "{name}: está cifrado, o este inicio de sesión no puede ver su definición"
        }
        "{name}: its definition creates {other}, as after sp_rename" => {
            "{name}: su definición crea {other}, como ocurre después de sp_rename"
        }
        "{name}, without {part}" => "{name}, sin {part}",
        "The data of {name}: this login can't see one of its columns" => {
            "Los datos de {name}: este inicio de sesión no puede ver una de sus columnas"
        }
        "The data of {name}: this login can't see it, or none of its columns takes a value" => {
            "Los datos de {name}: este inicio de sesión no puede verla, o ninguna de sus columnas admite valores"
        }
        "The data of {name}: {column} is {type}, which can't be written whole" => {
            "Los datos de {name}: {column} es {type}, que no se puede escribir completo"
        }
        "The data of {name}: {column} has a type of its own, which can't be written whole" => {
            "Los datos de {name}: {column} es de un tipo propio, que no se puede escribir completo"
        }
        "Generate another" => "Generar otro",
        "Write it to a file" => "Escribirlo en un archivo",
        "No file was left: a part of a script would pass for a whole one." => {
            "No quedó ningún archivo: un script a medias podría pasar por completo."
        }
        "Nothing was given: a part of a script would pass for a whole one." => {
            "No se entregó nada: un script a medias podría pasar por completo."
        }
        "The unfinished file couldn't be removed. Don't use it: {path}" => {
            "No se pudo eliminar el archivo incompleto. No lo uses: {path}"
        }
        "The script is larger than {size}, too much for the editor or the clipboard. Write it to a file." => {
            "El script ocupa más de {size}, demasiado para el editor o el portapapeles. Escríbelo en un archivo."
        }
        "A value of {table}, in its row {row}, didn't come as it was asked for." => {
            "Un valor de {table}, en su fila {row}, no llegó como se pidió."
        }
        "The rows written of {table} aren't as many as the server sent." => {
            "Las filas escritas de {table} no son tantas como las que envió el servidor."
        }
        "The file couldn't be written: {error}" => "No se pudo escribir el archivo: {error}",
        // Importing: the steps.
        "Import data into “{name}”" => "Importar datos en “{name}”",
        "Destination" => "Destino",
        "Check" => "Comprobación",
        "Review and import" => "Revisar e importar",
        "Choose the file" => "Elegir el archivo",
        // The file.
        "Drop here an Excel, CSV or OpenDocument file" => {
            "Suelta aquí un archivo de Excel, CSV u OpenDocument"
        }
        "Choose a file…" => "Elegir un archivo…",
        "Choose another…" => "Elegir otro…",
        "Choose a file." => "Elige un archivo.",
        "Reading the file and its types…" => "Leyendo el archivo y sus tipos…",
        "The file can't be imported: {error}" => "El archivo no se puede importar: {error}",
        "It has nothing inside." => "No tiene nada dentro.",
        "It is too large: at most {limit}." => "Es demasiado grande: {limit} como máximo.",
        "What it has compressed inside is too large: at most {limit}." => {
            "Lo que contiene comprimido es demasiado grande: {limit} como máximo."
        }
        "It has too many cells: at most {limit}." => {
            "Tiene demasiadas celdas: {limit} como máximo."
        }
        "Its text is too long: at most {limit}." => {
            "Su texto es demasiado largo: {limit} como máximo."
        }
        "It is protected with a password. Save a copy without it and import that one." => {
            "Está protegido con contraseña. Guarda una copia sin ella e importa esa."
        }
        "It is damaged or can't be read: {error}" => "Está dañado o no se puede leer: {error}",
        "It isn't a spreadsheet nor a text file." => {
            "No es una hoja de cálculo ni un archivo de texto."
        }
        "It doesn't have that sheet." => "No tiene esa hoja.",
        "Encoding" => "Codificación",
        "Between columns" => "Entre columnas",
        "Comma" => "Coma",
        "Semicolon" => "Punto y coma",
        "Tab" => "Tabulación",
        "Bar |" => "Barra |",
        "Sheet" => "Hoja",
        "{name} (hidden)" => "{name} (oculta)",
        "The first row has the columns' names" => {
            "La primera fila tiene los nombres de las columnas"
        }
        "{rows} rows and {columns} columns" => "{rows} filas y {columns} columnas",
        "…and {count} more columns" => "…y {count} columnas más",
        "The file has no rows to import." => "El archivo no tiene filas que importar.",
        "Found in the file:" => "Encontrado en el archivo:",
        "Cells with an error, as #N/A, read as empty: {count}" => {
            "Celdas con un error, como #N/A, leídas como vacías: {count}"
        }
        "Formulas without their result in the file, read as empty: {count}. Open it in Excel and save it again to have them" => {
            "Fórmulas sin su resultado en el archivo, leídas como vacías: {count}. Ábrelo en Excel y guárdalo otra vez para tenerlas"
        }
        "Whole numbers of 16 digits or more, whose last digits the spreadsheet already lost: {count}" => {
            "Números enteros de 16 dígitos o más, cuyos últimos dígitos ya perdió la hoja de cálculo: {count}"
        }
        "Dates of 29 February 1900, a day that didn't exist, read as text: {count}" => {
            "Fechas del 29 de febrero de 1900, un día que no existió, leídas como texto: {count}"
        }
        "Times, or dates of 1 January 1904, that the file doesn't tell apart, read as numbers: {count}" => {
            "Horas, o fechas del 1 de enero de 1904, que el archivo no distingue, leídas como números: {count}"
        }
        "Merged cells, of which only the first has the value: {count}" => {
            "Celdas combinadas, de las que solo la primera tiene el valor: {count}"
        }
        "Blank rows between others, left out: {count}" => {
            "Filas en blanco entre otras, omitidas: {count}"
        }
        "Rows with more or fewer values than the first: {count}" => {
            "Filas con más o menos valores que la primera: {count}"
        }
        "Quotes that never close, so the rest of the file is one value: {count}" => {
            "Comillas que nunca se cierran, así que el resto del archivo es un solo valor: {count}"
        }
        "Characters that aren't valid in this encoding, shown as �: {count}. Try another encoding" => {
            "Caracteres que no son válidos en esta codificación, mostrados como �: {count}. Prueba con otra codificación"
        }
        // Where it goes.
        "Into" => "Importar en",
        "A new table" => "Una tabla nueva",
        "A table that is there" => "Una tabla que ya existe",
        "Choose the table." => "Elige la tabla.",
        "Reading the database's tables…" => "Leyendo las tablas de la base de datos…",
        "Reading its columns…" => "Leyendo sus columnas…",
        "The table isn't there, or this login can't see its columns." => {
            "La tabla no está, o este inicio de sesión no puede ver sus columnas."
        }
        "Schema" => "Esquema",
        "Table name" => "Nombre de la tabla",
        "There is a table with this name: the server won't make another. Change the name, or import into that one." => {
            "Ya hay una tabla con este nombre: el servidor no creará otra. Cambia el nombre o importa en esa."
        }
        "Primary key" => "Clave primaria",
        "No key" => "Ninguna",
        "The numbering" => "La numeración",
        "Add a first column that numbers the rows" => {
            "Agregar una primera columna que numere las filas"
        }
        "Its name" => "Su nombre",
        "nothing fills it" => "nada la llena",
        "left out" => "se omite",
        "Columns of the file that don't go in ({count}): {names}" => {
            "Columnas del archivo que no entran ({count}): {names}"
        }
        "Some columns read in two ways: say how before going on." => {
            "Algunas columnas se leen de dos maneras: indica cómo antes de seguir."
        }
        // A column's settings.
        "Type" => "Tipo",
        "How many characters" => "Cuántos caracteres",
        "Digits, and how many are decimals" => "Dígitos, y cuántos son decimales",
        "Decimals of its seconds" => "Decimales de sus segundos",
        "In the primary key" => "En la clave primaria",
        "Empty cells go in as an empty text" => "Lo vacío entra como texto vacío",
        "It can be empty (NULL)" => "Puede estar vacía (NULL)",
        "How its numbers are written" => "Cómo se escriben sus números",
        "What goes first in its dates" => "Qué va primero en sus fechas",
        "Day" => "El día",
        "Month" => "El mes",
        "Leave it as text" => "Dejarla como texto",
        "Finding its type…" => "Buscando su tipo…",
        "Examples" => "Ejemplos",
        "Filled with" => "Se llena con",
        "The server calculates it." => "La calcula el servidor.",
        "It numbers itself: filling it writes the file's numbers instead." => {
            "Se numera sola: si la llenas, se escriben los números del archivo."
        }
        "It has a value of its own when nothing fills it." => {
            "Tiene un valor propio cuando nada la llena."
        }
        "It can't be empty." => "No puede estar vacía.",
        // Why a column gets its type.
        "It has no values to tell its type by." => "No tiene valores de los que deducir su tipo.",
        "All of its values are true or false." => "Todos sus valores son verdadero o falso.",
        "All of its values are whole numbers." => "Todos sus valores son números enteros.",
        "All of its values are numbers, some with decimals." => {
            "Todos sus valores son números, algunos con decimales."
        }
        "Its numbers have more digits than a decimal should copy." => {
            "Sus números tienen más dígitos de los que un decimal debería copiar."
        }
        "All of its values are dates." => "Todos sus valores son fechas.",
        "All of its values are times." => "Todos sus valores son horas.",
        "Its values are dates, some with their time." => {
            "Sus valores son fechas, algunas con su hora."
        }
        "All of its values are GUIDs." => "Todos sus valores son GUID.",
        "Its values are text." => "Sus valores son texto.",
        "It has values of several kinds, so it is text." => {
            "Tiene valores de varios tipos, así que es texto."
        }
        "They look like codes, not amounts: as numbers they would lose zeros or signs." => {
            "Parecen códigos, no cantidades: como números perderían ceros o signos."
        }
        "1.234 can be a thousand or one and a bit: say how it reads." => {
            "1.234 puede ser mil y pico o uno y pico: indica cómo se lee."
        }
        "03/04/2024 can be in March or in April: say how it reads." => {
            "03/04/2024 puede ser en marzo o en abril: indica cómo se lee."
        }
        // What doesn't fit.
        "Checking every value against its column…" => "Comprobando cada valor con su columna…",
        "All of it fits: {count} rows." => "Todo entra: {count} filas.",
        "Nothing can be imported yet. Each line below goes to its column's settings." => {
            "Todavía no se puede importar nada. Cada línea de abajo lleva a los ajustes de su columna."
        }
        "Correct what doesn't fit before importing." => {
            "Corrige lo que no entra antes de importar."
        }
        "The first {count}:" => "Los primeros {count}:",
        "Longer than the {count} its column takes" => {
            "Más largo que los {count} que admite su columna"
        }
        "Empty, and its column can't be" => "Vacío, y su columna no puede estarlo",
        "Not written as its column's type" => "No está escrito como el tipo de su columna",
        "Too large or too small for its column, or a date that doesn't exist" => {
            "Demasiado grande o pequeño para su columna, o una fecha que no existe"
        }
        "It would lose decimals" => "Perdería decimales",
        "It has a character that a script can't carry" => {
            "Tiene un carácter que un script no puede llevar"
        }
        "Its number format hasn't been chosen" => "No se ha elegido su formato de número",
        "The order of its date hasn't been chosen" => "No se ha elegido el orden de su fecha",
        "A date column would lose its time" => "Una columna de fecha perdería su hora",
        "The file wasn't read whole." => "El archivo no se leyó completo.",
        "No column of the file goes in." => "Ninguna columna del archivo entra.",
        "The table needs a name, of at most 128 characters." => {
            "La tabla necesita un nombre, de 128 caracteres como máximo."
        }
        "It needs a name, of at most 128 characters." => {
            "Necesita un nombre, de 128 caracteres como máximo."
        }
        "Another column has this name." => "Otra columna tiene este nombre.",
        "Nothing can be written in this type, or its size is out of range." => {
            "No se puede escribir nada en este tipo, o su tamaño está fuera de rango."
        }
        "It can't be empty, and nothing fills it." => "No puede estar vacía, y nada la llena.",
        "The server calculates it: it can't be filled." => {
            "La calcula el servidor: no se puede llenar."
        }
        "The numbering column needs a name that no other column has." => {
            "La columna de numeración necesita un nombre que no tenga ninguna otra."
        }
        "The primary key needs at least one column, and none of nvarchar(max)." => {
            "La clave primaria necesita al menos una columna, y ninguna de nvarchar(max)."
        }
        // The review and the run.
        "{rows} rows go to {table}. All of it is written, or nothing." => {
            "{rows} filas van a {table}. Se escribe todo, o nada."
        }
        "What will run, with its first rows" => "Lo que se va a ejecutar, con sus primeras filas",
        "Import into this table?" => "¿Importar en esta tabla?",
        "Import anyway" => "Importar de todos modos",
        "Importing…" => "Importando…",
        "{count} of {total} rows" => "{count} de {total} filas",
        "Stop the import and close?" => "¿Detener la importación y cerrar?",
        "What it wrote so far is undone." => "Se deshace lo que haya escrito hasta ahora.",
        "All of its rows were written." => "Se escribieron todas sus filas.",
        "Stopped: nothing was written." => "Detenido: no se escribió nada.",
        "It failed: nothing was written." => "Falló: no se escribió nada.",
        "It isn't known whether it was written: look at the table before importing again." => {
            "No se sabe si se escribió: mira la tabla antes de importar otra vez."
        }
        "Look at the table" => "Ver la tabla",
        _ => return None,
    })
}

//! Spanish text of the cards of SQL's functions (`sql::functions`) and of the panel
//! that shows them.

pub(super) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        // The panel.
        "Functions…" => "Funciones…",
        "Search by name or by what it does: date, round" => {
            "Busca por nombre o por lo que hace: fecha, redondear"
        }
        "All of them" => "Todas",
        "{count} function" => "{count} función",
        "{count} functions" => "{count} funciones",
        "choose" => "elegir",
        "group" => "grupo",
        "write" => "escribir",
        "No function matches “{text}”" => "Ninguna función coincide con “{text}”",
        "Try what it does: “date”, “round” or “join texts”." => {
            "Prueba con lo que hace: “fecha”, “redondear” o “unir textos”."
        }
        "Clear the search" => "Borrar la búsqueda",
        "To see the functions of a database, connect to its server." => {
            "Para ver las funciones de una base de datos, conéctate a su servidor."
        }
        "Reading the functions of {database}…" => "Leyendo las funciones de {database}…",
        "The functions of {database} couldn't be read." => {
            "No se pudieron leer las funciones de {database}."
        }
        "{database} has no functions of its own." => "{database} no tiene funciones propias.",
        "There may be more: the database has more objects than the app reads." => {
            "Puede haber más: la base tiene más objetos de los que lee la app."
        }
        "They couldn't be read again: they may have changed." => {
            "No se pudieron volver a leer: pueden haber cambiado."
        }
        // The card.
        "The database has no description of it." => "La base no tiene una descripción.",
        "What it takes" => "Parámetros",
        "It takes no parameters." => "No lleva parámetros.",
        "can be left out" => "opcional",
        "instead of *" => "en vez de *",
        "{count} more" => "{count} más",
        "Returns" => "Devuelve",
        "a table" => "una tabla",
        "a table: {columns}" => "una tabla: {columns}",
        "It goes after FROM, like a table." => "Se usa después de FROM, como una tabla.",
        "Since SQL Server {version}" => "Desde SQL Server {version}",
        // While its gaps are filled.
        "{at} of {count}" => "{at} de {count}",
        "It also takes {names}" => "También acepta {names}",
        "write and go on" => "escribir y seguir",
        "next" => "siguiente",
        "finish" => "terminar",
        "leave" => "salir",
        // The groups.
        "Date and time" => "Fecha y hora",
        "Totals" => "Totales",
        "Over a window" => "Por ventana",
        "Conversion" => "Conversión",
        "Nulls and conditions" => "Valores nulos y condiciones",
        "About the system" => "Del sistema",
        "In this database" => "De esta base de datos",
        // What each one does.
        "Counts how many characters a text has." => "Cuenta cuántos caracteres tiene un texto.",
        "Takes the first characters of a text." => "Toma los primeros caracteres de un texto.",
        "Takes the last characters of a text." => "Toma los últimos caracteres de un texto.",
        "Takes a piece of a text from a position." => {
            "Toma un trozo de un texto desde una posición."
        }
        "Looks for a text inside another and tells its position." => {
            "Busca un texto dentro de otro y dice en qué posición está."
        }
        "Looks for a pattern with wildcards and tells where it starts." => {
            "Busca un patrón con comodines y dice dónde empieza."
        }
        "Changes a text for another every time it appears." => {
            "Cambia un texto por otro todas las veces que aparece."
        }
        "Removes the spaces at the start and at the end." => {
            "Quita los espacios del principio y del final."
        }
        "Removes the spaces at the start." => "Quita los espacios del principio.",
        "Removes the spaces at the end." => "Quita los espacios del final.",
        "Turns a text into capital letters." => "Pasa un texto a mayúsculas.",
        "Turns a text into small letters." => "Pasa un texto a minúsculas.",
        "Joins several values into a single text." => "Une varios valores en un solo texto.",
        "Joins several values with a separator between them." => {
            "Une varios valores con un separador entre ellos."
        }
        "Removes a piece and puts another text in its place." => {
            "Quita un trozo y pone otro texto en su lugar."
        }
        "Writes a number or a date in the format you ask for." => {
            "Escribe un número o una fecha con el formato que pidas."
        }
        "Repeats a text several times." => "Repite un texto varias veces.",
        "Separates a text into rows." => "Separa un texto en filas.",
        "Changes each character for another, one by one." => {
            "Cambia cada carácter por otro, uno a uno."
        }
        "Turns a text back to front." => "Da vuelta un texto.",
        "Gives a number of spaces." => "Devuelve una cantidad de espacios.",
        "Puts a name between brackets." => "Encierra un nombre entre corchetes.",
        "Gives the character that a code has." => "Devuelve el carácter que tiene un código.",
        "Gives the code of the first character." => "Devuelve el código del primer carácter.",
        "Gives the server's date and time." => "Da la fecha y la hora del servidor.",
        "Adds time to a date, or takes it away." => "Suma o resta tiempo a una fecha.",
        "Counts how much time there is between two dates." => {
            "Cuenta cuánto tiempo hay entre dos fechas."
        }
        "Takes a part of the date, as a number." => "Saca una parte de la fecha, como número.",
        "Takes a part of the date, by its name." => "Saca una parte de la fecha, con su nombre.",
        "Takes the year of a date." => "Saca el año de una fecha.",
        "Takes the month of a date, from 1 to 12." => "Saca el mes de una fecha, de 1 a 12.",
        "Takes the day of the month of a date." => "Saca el día del mes de una fecha.",
        "Gives the last day of the month." => "Da el último día del mes.",
        "Cuts a date down to the start of the month, of the day…" => {
            "Recorta una fecha al comienzo del mes, del día…"
        }
        "Builds a date from a year, a month and a day." => "Arma una fecha con año, mes y día.",
        "Builds a date with its time." => "Arma una fecha con su hora.",
        "Builds a date with its time and its time zone offset." => {
            "Arma una fecha con su hora y su desfase horario."
        }
        "Gives the server's date and time, with more precision." => {
            "Da la fecha y la hora del servidor, con más precisión."
        }
        "Gives the date and time in UTC." => "Da la fecha y la hora en UTC.",
        "Gives the date, the time and the time zone offset." => {
            "Da la fecha, la hora y el desfase horario."
        }
        "The same as GETDATE, without parentheses." => "Lo mismo que GETDATE, sin paréntesis.",
        "Tells whether a text is a date: 1 yes, 0 no." => {
            "Dice si un texto es una fecha: 1 sí, 0 no."
        }
        "Like DATEDIFF, for very large differences." => {
            "Como DATEDIFF, para diferencias muy grandes."
        }
        "Groups dates into equal stretches, like every 2 weeks." => {
            "Agrupa fechas en tramos iguales, como cada 2 semanas."
        }
        "Rounds a number." => "Redondea un número.",
        "Rounds up, to the next whole number." => "Redondea hacia arriba, al entero siguiente.",
        "Rounds down, to the previous whole number." => "Redondea hacia abajo, al entero anterior.",
        "Takes away the minus sign." => "Quita el signo menos.",
        "Raises a number to a power." => "Eleva un número a una potencia.",
        "Works out the square root." => "Calcula la raíz cuadrada.",
        "Multiplies a number by itself." => "Multiplica un número por sí mismo.",
        "Tells whether it is positive (1), zero (0) or negative (-1)." => {
            "Dice si es positivo (1), cero (0) o negativo (-1)."
        }
        "Gives a random number between 0 and 1." => "Da un número al azar entre 0 y 1.",
        "Works out the logarithm; without a base, the natural one." => {
            "Calcula el logaritmo; sin base, el natural."
        }
        "Creates rows with consecutive numbers." => "Crea filas con números seguidos.",
        "Adds up the values of a column." => "Suma los valores de una columna.",
        "Counts rows." => "Cuenta filas.",
        "Works out the average." => "Calcula el promedio.",
        "Gives the smallest value." => "Da el valor más pequeño.",
        "Gives the largest value." => "Da el valor más grande.",
        "Joins the texts of several rows into one." => {
            "Une los textos de varias filas en uno solo."
        }
        "Like COUNT, for more than 2,147 million rows." => {
            "Como COUNT, para más de 2.147 millones de filas."
        }
        "Counts distinct values approximately, and fast." => {
            "Cuenta valores distintos de forma aproximada y rápida."
        }
        "Measures how far the values are from the average." => {
            "Mide cuánto se alejan los valores del promedio."
        }
        "Works out the variance." => "Calcula la varianza.",
        "Numbers the rows: 1, 2, 3…" => "Numera las filas: 1, 2, 3…",
        "Gives the place; ties share it and then it skips." => {
            "Da el puesto; los empates comparten y luego salta."
        }
        "Gives the place; ties share it and it doesn't skip." => {
            "Da el puesto; los empates comparten y no salta."
        }
        "Brings a value from an earlier row." => "Trae un valor de una fila anterior.",
        "Brings a value from a later row." => "Trae un valor de una fila siguiente.",
        "Brings the value of the first row." => "Trae el valor de la primera fila.",
        "Brings the value of the last row." => "Trae el valor de la última fila.",
        "Shares the rows out into even groups." => "Reparte las filas en grupos parejos.",
        "Gives the place between 0 and 1." => "Da el puesto entre 0 y 1.",
        "Tells what part of the rows has that value or an earlier one." => {
            "Dice qué parte de las filas queda en ese valor o antes."
        }
        "Works out a percentile; with 0.5 it gives the median." => {
            "Calcula un percentil; con 0.5 da la mediana."
        }
        "Converts a value to another type." => "Convierte un valor a otro tipo.",
        "Converts a value and chooses how the date is written." => {
            "Convierte un valor y elige cómo se escribe la fecha."
        }
        "Like CAST, but gives null if it can't." => "Como CAST, pero da nulo si no se puede.",
        "Like CONVERT, but gives null if it can't." => "Como CONVERT, pero da nulo si no se puede.",
        "Reads a date or a number written in a language." => {
            "Lee una fecha o un número escritos en un idioma."
        }
        "Like PARSE, but gives null if it can't." => "Como PARSE, pero da nulo si no se puede.",
        "Tells whether a text can be a number: 1 yes, 0 no." => {
            "Dice si un texto puede ser número: 1 sí, 0 no."
        }
        "Turns a number into text, aligned to the right." => {
            "Pasa un número a texto, alineado a la derecha."
        }
        "Changes a null for another value." => "Cambia un nulo por otro valor.",
        "Gives the first one that isn't null." => "Devuelve el primero que no sea nulo.",
        "Gives null if the two values are equal." => {
            "Devuelve nulo si los dos valores son iguales."
        }
        "Chooses between two values by a condition." => {
            "Elige entre dos valores según una condición."
        }
        "Chooses a value from a list by its number." => {
            "Elige un valor de una lista por su número."
        }
        "Gives the largest of several values of the same row." => {
            "Da el mayor de varios valores de la misma fila."
        }
        "Gives the smallest of several values of the same row." => {
            "Da el menor de varios valores de la misma fila."
        }
        "Takes a single value out of a JSON." => "Saca un valor suelto de un JSON.",
        "Takes an object or a list out of a JSON." => "Saca un objeto o una lista de un JSON.",
        "Turns a JSON into rows." => "Convierte un JSON en filas.",
        "Tells whether a text is valid JSON: 1 yes, 0 no." => {
            "Dice si un texto es JSON válido: 1 sí, 0 no."
        }
        "Changes a value inside a JSON." => "Cambia un valor dentro de un JSON.",
        "Builds a JSON object." => "Arma un objeto JSON.",
        "Builds a JSON list." => "Arma una lista JSON.",
        "Tells whether a JSON has that field: 1 yes, 0 no." => {
            "Dice si un JSON tiene ese campo: 1 sí, 0 no."
        }
        "Creates a unique identifier." => "Crea un identificador único.",
        "Gives the last Id your INSERT created." => "Da el último Id que creó tu INSERT.",
        "Tells how many rows the previous statement touched." => {
            "Dice cuántas filas tocó la instrucción anterior."
        }
        "Gives the name of the database." => "Da el nombre de la base de datos.",
        "Gives the number of a table or another object." => {
            "Da el número de una tabla u otro objeto."
        }
        "Gives the name of an object by its number." => "Da el nombre de un objeto por su número.",
        "Gives the name of the account connected." => "Da el nombre de la cuenta conectada.",
        "Gives the name of the computer connected." => "Da el nombre del equipo conectado.",
        "Tells how many bytes a value takes." => "Dice cuántos bytes ocupa un valor.",
        "Works out the hash of a value." => "Calcula la huella de un valor.",
        "Gives the error's message, inside CATCH." => "Da el mensaje del error, dentro de CATCH.",
        "Gives the error's number, inside CATCH." => "Da el número del error, dentro de CATCH.",
        "Gives the error's line, inside CATCH." => "Da la línea del error, dentro de CATCH.",
        "Gives the procedure where it failed, inside CATCH." => {
            "Da el procedimiento donde falló, dentro de CATCH."
        }
        "Gives the error's severity, inside CATCH." => "Da la gravedad del error, dentro de CATCH.",
        "Gives the error's state, inside CATCH." => "Da el estado del error, dentro de CATCH.",
        "Tells how the transaction is: 1, 0 or -1." => "Dice cómo está la transacción: 1, 0 o -1.",
        // Notes about them.
        "It doesn't count the spaces at the end. With varchar(max) or nvarchar(max) it gives bigint." => {
            "No cuenta los espacios del final. Con varchar(max) o nvarchar(max) devuelve bigint."
        }
        "If it doesn't find it, it gives 0." => "Si no lo encuentra, devuelve 0.",
        "A null value counts as an empty text. With + the whole result would be null." => {
            "Un valor nulo cuenta como texto vacío. Con + todo el resultado sería nulo."
        }
        "It skips the null values, without repeating the separator." => {
            "Se salta los valores nulos, sin repetir el separador."
        }
        "In queries with many rows it is slow; CONVERT is faster." => {
            "En consultas de muchas filas es lenta; CONVERT va más rápido."
        }
        "It also depends on the database: it needs compatibility level 130 or higher." => {
            "También depende de la base: necesita nivel de compatibilidad 130 o más."
        }
        "CHAR(10) is a line break." => "CHAR(10) es un salto de línea.",
        "If the date is written between quotes, it gives datetime." => {
            "Si la fecha va escrita entre comillas, devuelve datetime."
        }
        "It counts changes of part: from December 31 to January 1 is already 1 year." => {
            "Cuenta cambios de parte: del 31 de diciembre al 1 de enero ya da 1 año."
        }
        "The name comes in the language of the connection." => {
            "El nombre sale en el idioma de la conexión."
        }
        "With a datetime2 value it gives 0." => "Con un valor datetime2 devuelve 0.",
        "A decimal keeps its digits: the ones left over become zero." => {
            "Un decimal conserva sus cifras: las que sobran quedan en cero."
        }
        "With a whole base the result is whole. Write 2.0 if you want decimals." => {
            "Con una base entera el resultado es entero. Escribe 2.0 si quieres decimales."
        }
        "In a query it gives every row the same value." => {
            "En una consulta da el mismo valor a todas las filas."
        }
        "It also depends on the database: it needs compatibility level 160." => {
            "También depende de la base: necesita nivel de compatibilidad 160."
        }
        "int gives int, decimal gives decimal(38, s), money gives money. Nulls don't count." => {
            "int da int, decimal da decimal(38, s), money da money. Los nulos no cuentan."
        }
        "COUNT(DISTINCT ClienteId) counts distinct customers." => {
            "COUNT(DISTINCT ClienteId) cuenta clientes distintos."
        }
        "With an int column, the average comes without decimals." => {
            "Con una columna int, el promedio sale sin decimales."
        }
        "Over 8,000 bytes it fails: convert it to nvarchar(max) first." => {
            "Si pasa de 8.000 bytes da error: conviértelo antes a nvarchar(max)."
        }
        "Without the ROWS part it only looks up to the current row, so it is written whole." => {
            "Sin la parte de ROWS solo mira hasta la fila actual, por eso se escribe completa."
        }
        "If it can't be converted, the query fails. TRY_CAST gives null." => {
            "Si no se puede convertir, la consulta da error. TRY_CAST devuelve nulo."
        }
        "It also gives 1 with lone signs like $ or -. TRY_CAST is safer." => {
            "También da 1 con signos sueltos como $ o -. TRY_CAST es más seguro."
        }
        "If the replacement is longer than the first value, it cuts it." => {
            "Si el reemplazo es más largo que el primer valor, lo corta."
        }
        "It is useful to avoid dividing by zero." => "Sirve para no dividir entre cero.",
        "For an object or a list use JSON_QUERY." => "Para un objeto o una lista usa JSON_QUERY.",
        "The database needs compatibility level 130 or higher. With WITH you choose the columns." => {
            "La base necesita nivel de compatibilidad 130 o más. Con WITH eliges las columnas."
        }
        "It gives null if it doesn't exist." => "Da nulo si no existe.",
        "It counts bytes, not letters: with nvarchar there are 2 per letter." => {
            "Cuenta bytes, no letras: con nvarchar son 2 por letra."
        }
        "MD5 and SHA1 still work, but they are deprecated." => {
            "MD5 y SHA1 siguen funcionando, pero están en desuso."
        }
        "Outside CATCH it gives null." => "Fuera de CATCH da nulo.",
        "1: open, and it can be committed. 0: there is none. -1: it can only be undone." => {
            "1: abierta y se puede confirmar. 0: no hay. -1: solo se puede deshacer."
        }
        // What their parameters are.
        "The text that is measured" => "El texto que se mide",
        "Where they are taken from" => "De dónde se toman",
        "How many characters" => "Cuántos caracteres",
        "Where it is taken from" => "De dónde se toma",
        "Position of the first one; it starts at 1" => "Posición del primero; empieza en 1",
        "What is looked for" => "Lo que se busca",
        "Where it is looked for" => "Dónde se busca",
        "From which position to look" => "Desde qué posición buscar",
        "With % and brackets, as in LIKE" => "Con % y corchetes, como en LIKE",
        "Where it is changed" => "Dónde se cambia",
        "What is removed" => "Lo que se quita",
        "What is put" => "Lo que se pone",
        "Removes these instead of spaces" => "Quita estos en vez de espacios",
        "The text that is cleaned" => "El texto que se limpia",
        "Removes these instead of spaces. Since 2022" => {
            "Quita estos en vez de espacios. Desde 2022"
        }
        "The text that is changed" => "El texto que se cambia",
        "The first one" => "El primero",
        "The second one" => "El segundo",
        "Up to 254 in all" => "Hasta 254 en total",
        "What goes between each one" => "Lo que va entre cada uno",
        "Position where it starts; the first one is 1" => "Posición donde empieza; la primera es 1",
        "How many characters are removed" => "Cuántos caracteres se quitan",
        "What is written" => "Lo que se escribe",
        ".NET pattern" => "Patrón de .NET",
        "Language and country: 'es-EC'" => "Idioma y país: 'es-EC'",
        "What is repeated" => "Lo que se repite",
        "How many times" => "Cuántas veces",
        "What is separated" => "Lo que se separa",
        "A single character" => "Un solo carácter",
        "With 1 it adds the ordinal column. Since 2022" => {
            "Con 1 agrega la columna ordinal. Desde 2022"
        }
        "The ones that are changed" => "Los que se cambian",
        "The new ones, in the same order and number" => "Los nuevos, en el mismo orden y cantidad",
        "The text that is turned" => "El texto que se invierte",
        "How many spaces" => "Cuántos espacios",
        "Up to 128 characters" => "Hasta 128 caracteres",
        "Another sign instead of brackets" => "Otro signo en vez de corchetes",
        "From 0 to 255" => "De 0 a 255",
        "It only looks at the first one" => "Solo mira el primero",
        "Which part of the date" => "Qué parte de la fecha",
        "How much to add; with a minus sign, it takes away" => {
            "Cuánto sumar; con signo menos, resta"
        }
        "The date it starts from" => "La fecha de la que se parte",
        "The first date" => "La primera fecha",
        "The second date" => "La segunda fecha",
        "Of which date" => "De qué fecha",
        "Any day of that month" => "Cualquier día de ese mes",
        "Months that are added before" => "Meses que se suman antes",
        "The date that is cut down" => "La fecha que se recorta",
        "The year" => "El año",
        "From 1 to 12" => "De 1 a 12",
        "The day of the month" => "El día del mes",
        "From 0 to 23" => "De 0 a 23",
        "From 0 to 59" => "De 0 a 59",
        "From 0 to 999" => "De 0 a 999",
        "Part of the second, by the precision" => "Parte del segundo, según la precisión",
        "Hours away from UTC" => "Horas de diferencia con UTC",
        "Minutes away, with the same sign" => "Minutos de diferencia, con el mismo signo",
        "Decimals of the second, from 0 to 7. A written number, not a column" => {
            "Decimales del segundo, de 0 a 7. Un número escrito, no una columna"
        }
        "What is checked" => "Lo que se revisa",
        "How many parts each stretch lasts" => "Cuántas partes dura cada tramo",
        "It doesn't take a date between quotes" => "No acepta una fecha entre comillas",
        "Where they are counted from; without it, 1900-01-01" => {
            "Desde dónde se cuentan; si falta, 1900-01-01"
        }
        "The one that is rounded" => "El que se redondea",
        "How many it keeps; a negative one rounds tens, hundreds…" => {
            "Cuántos deja; negativo redondea decenas, centenas…"
        }
        "With 1 it cuts instead of rounding" => "Con 1 corta en vez de redondear",
        "The number" => "El número",
        "The base" => "La base",
        "What it is raised to" => "A cuánto se eleva",
        "It can't be negative" => "No puede ser negativo",
        "With the same one, the same number always comes out" => {
            "Con la misma, sale siempre el mismo número"
        }
        "Greater than zero" => "Mayor que cero",
        "Since 2012" => "Desde 2012",
        "The last one" => "El último",
        "How far apart; without it, 1" => "De cuánto en cuánto; si falta, 1",
        "Counts each repeated value only once" => "Cuenta una sola vez cada valor repetido",
        "Which column" => "Qué columna",
        "Counts them all, also the ones with nulls" => "Cuenta todas, también las que tienen nulos",
        "Counts only the rows where it isn't null" => "Cuenta solo las filas donde no es nula",
        "Which column is joined" => "Qué columna se une",
        "In which order they are joined" => "En qué orden se unen",
        "In which order they are numbered" => "En qué orden se numeran",
        "Starts again in each group" => "Empieza de nuevo en cada grupo",
        "Which column rules the order" => "Qué columna manda el orden",
        "What is brought" => "Qué se trae",
        "How many rows back; without it, 1" => "Cuántas filas atrás; si falta, 1",
        "What to put if there is no row; without it, null" => {
            "Qué poner si no hay fila; si falta, nulo"
        }
        "How many rows ahead; without it, 1" => "Cuántas filas adelante; si falta, 1",
        "How many groups" => "Cuántos grupos",
        "From 0.0 to 1.0" => "De 0.0 a 1.0",
        "Which column is measured" => "Qué columna se mide",
        "What is converted" => "Lo que se convierte",
        "To which type it goes" => "A qué tipo se pasa",
        "103 gives 14/03/2026 · 120 gives 2026-03-14 09:26:53" => {
            "103 da 14/03/2026 · 120 da 2026-03-14 09:26:53"
        }
        "How the date is written" => "Cómo está escrita la fecha",
        "What is read" => "Lo que se lee",
        "The language and country it is written in" => "En qué idioma y país está escrito",
        "Total width; without it, 10" => "Ancho total; si falta, 10",
        "Up to 16; without it, 0" => "Hasta 16; si falta, 0",
        "What can be null" => "Lo que puede ser nulo",
        "What is put if it is null" => "Lo que se pone si es nulo",
        "The first one looked at" => "El primero que se mira",
        "The next one" => "El siguiente",
        "As many as you need" => "Todos los que hagan falta",
        "The one that is given back" => "El que se devuelve",
        "What it is compared with" => "Con cuál se compara",
        "Something that is met or not" => "Algo que se cumple o no",
        "What it gives if it is met" => "Lo que da si se cumple",
        "What it gives if not" => "Lo que da si no",
        "Which one; the first one is 1" => "Cuál; el primero es 1",
        "The JSON text" => "El texto JSON",
        "It starts with $, like '$.cliente.ciudad'" => "Empieza en $, como '$.cliente.ciudad'",
        "VALUE, ARRAY, OBJECT or SCALAR. Since 2022" => "VALUE, ARRAY, OBJECT o SCALAR. Desde 2022",
        "The new value" => "El valor nuevo",
        "The field's name, and a colon" => "El nombre del campo, y dos puntos",
        "Its value" => "Su valor",
        "Separated by commas" => "Separadas con coma",
        "Of which database; without it, the current one" => "De qué base; si falta, la actual",
        "With its schema" => "Con su esquema",
        "'U' table, 'V' view, 'P' procedure" => "'U' tabla, 'V' vista, 'P' procedimiento",
        "The object's number" => "El número del objeto",
        "Of which account; without it, yours" => "De qué cuenta; si falta, la tuya",
        "What is measured" => "Lo que se mide",
        "It goes between quotes" => "Va entre comillas",
        "What it is worked out from" => "De qué se calcula",
        // Types, when words tell them.
        "varchar or nvarchar" => "varchar o nvarchar",
        "the same type as the text" => "el mismo tipo del texto",
        "any type" => "cualquier tipo",
        "a number or a date" => "número o fecha",
        "a table: value" => "una tabla: value",
        "a word from the list" => "palabra de la lista",
        "the same type as the date" => "el mismo tipo de la fecha",
        "the same type as the number" => "el mismo tipo del número",
        "the same as the start" => "el mismo del inicio",
        "a word" => "palabra",
        "it depends on the number" => "según el número",
        "every row" => "todas las filas",
        "the same type as the value" => "el mismo tipo del valor",
        "a column or a calculation" => "columna o cálculo",
        "int or bigint" => "int o bigint",
        "a fixed number" => "número fijo",
        "the type you ask for" => "el tipo que pidas",
        "the type of the first value" => "el tipo del primer valor",
        "the type with the highest precedence" => "el tipo de mayor prioridad",
        "a condition" => "condición",
        "a table: key, value, type" => "una tabla: key, value, type",
        "more keys" => "más claves",
        "varchar, nvarchar or varbinary" => "varchar, nvarchar o varbinary",
        // The names of the parameters, as they go in the script: without accents.
        "length" => "cantidad",
        "start" => "inicio",
        "find" => "busca",
        "pattern" => "patron",
        "replacement" => "reemplazo",
        "characters FROM" => "caracteres FROM",
        "characters" => "caracteres",
        "value1" => "valor1",
        "value2" => "valor2",
        "separator" => "separador",
        "new_text" => "nuevo",
        "value" => "valor",
        "format" => "formato",
        "culture" => "cultura",
        "times" => "veces",
        "translations" => "reemplazos",
        "name" => "nombre",
        "quote" => "comilla",
        "code" => "codigo",
        "part" => "parte",
        "number" => "numero",
        "date" => "fecha",
        "end" => "fin",
        "months" => "meses",
        "year" => "anio",
        "month" => "mes",
        "hour" => "hora",
        "minute" => "minuto",
        "second" => "segundo",
        "milliseconds" => "milesimas",
        "fraction" => "fraccion",
        "hour_offset" => "desfase_hora",
        "minute_offset" => "desfase_min",
        "origin" => "origen",
        "digits" => "decimales",
        "truncate" => "cortar",
        "power" => "potencia",
        "seed" => "semilla",
        "step" => "paso",
        "WITHIN GROUP (ORDER BY sorting)" => "WITHIN GROUP (ORDER BY orden)",
        "sorting" => "orden",
        "grouping" => "grupo",
        "offset" => "saltos",
        "groups" => "grupos",
        "percentile" => "percentil",
        "type" => "tipo",
        "style" => "estilo",
        "width" => "largo",
        "condition" => "condicion",
        "if_true" => "si_cumple",
        "if_false" => "si_no",
        "path" => "ruta",
        "kind" => "clase",
        "key" => "clave",
        "database_id" => "id_base",
        "algorithm" => "algoritmo",
        // What goes in their place, when it isn't the name.
        "'%pattern%'" => "'%patron%'",
        "'$.field'" => "'$.campo'",
        "'key'" => "'clave'",
        "'dbo.Table'" => "'dbo.Tabla'",
        // The words some take.
        "day" => "día",
        "calendar year" => "año",
        "week" => "semana",
        "three months" => "trimestre",
        "day of the year" => "día del año",
        "day of the week" => "día de la semana",
        "thousandth" => "milésima",
        "millionth" => "millonésima",
        "billionth" => "milmillonésima",
        "ISO week, from Monday" => "semana ISO, desde el lunes",
        "time zone offset" => "desfase horario",
        "whole number" => "número entero",
        "number with 2 decimals" => "número con 2 decimales",
        "text" => "texto",
        "text in any alphabet" => "texto de cualquier alfabeto",
        "only the date" => "solo la fecha",
        "date and time" => "fecha y hora",
        "only the time" => "solo la hora",
        "very large whole number" => "entero muy grande",
        "approximate number" => "número aproximado",
        "money" => "dinero",
        "yes or no: 1 or 0" => "sí o no: 1 o 0",
        "unique identifier" => "identificador único",
        // What to search them by.
        "length size measure count letters characters" => {
            "largo longitud tamaño medir contar letras caracteres"
        }
        "left start beginning first cut trim" => {
            "izquierda inicio principio primeros cortar recortar"
        }
        "right end last cut trim" => "derecha final últimos cortar recortar",
        "extract part piece cut trim middle" => "extraer parte pedazo trozo cortar recortar medio",
        "search find position contains where" => "buscar encontrar posición contiene dónde",
        "search pattern wildcard find position" => "buscar patrón comodín encontrar posición",
        "replace change substitute remove delete" => "reemplazar cambiar sustituir quitar borrar",
        "remove spaces clean trim blanks" => "quitar espacios limpiar recortar blancos",
        "remove spaces left clean blanks" => "quitar espacios izquierda limpiar blancos",
        "remove spaces right clean blanks" => "quitar espacios derecha limpiar blancos",
        "uppercase capitals" => "mayúsculas",
        "lowercase small" => "minúsculas",
        "join merge paste concatenate add text" => "unir juntar pegar concatenar sumar texto",
        "join merge paste concatenate comma separator" => {
            "unir juntar pegar concatenar coma separador"
        }
        "insert replace hide mask" => "insertar reemplazar ocultar enmascarar",
        "format date currency money thousands decimals mask" => {
            "formato dar formato fecha moneda miles decimales máscara"
        }
        "repeat fill zeros pad" => "repetir rellenar ceros",
        "separate divide split comma list rows" => "separar dividir partir coma lista filas",
        "remove accents replace characters" => "quitar tildes acentos reemplazar caracteres",
        "invert backwards" => "invertir al revés",
        "spaces fill blanks pad" => "espacios rellenar blancos",
        "brackets quotes name dynamic sql" => "corchetes comillas nombre sql dinámico",
        "character code line break tab" => "carácter código salto de línea tabulador",
        "code character" => "código carácter",
        "today now current date" => "hoy ahora actual fecha",
        "subtract add days months years due" => "restar sumar agregar días meses años vencimiento",
        "difference days between age overdue subtract" => {
            "diferencia días entre edad antigüedad mora restar"
        }
        "extract quarter week hour part" => "extraer trimestre semana hora parte",
        "name of the month day of the week" => "nombre del mes día de la semana",
        "year annual" => "año",
        "end of month last day closing" => "fin de mes último día cierre",
        "first day start of month truncate cut remove time" => {
            "primer día inicio de mes truncar recortar quitar hora"
        }
        "create build date numbers" => "crear armar fecha números",
        "create build date time numbers" => "crear armar fecha hora números",
        "create build date time zone" => "crear armar fecha hora zona horaria",
        "today now current date precision" => "hoy ahora actual fecha precisión",
        "today now universal utc" => "hoy ahora universal utc",
        "today now time zone" => "hoy ahora zona horaria",
        "today now current" => "hoy ahora actual",
        "validate is date check" => "validar es fecha comprobar",
        "difference milliseconds between" => "diferencia milisegundos entre",
        "group stretch interval fortnight" => "agrupar tramo intervalo quincena",
        "round rounding truncate decimals" => "redondear redondeo truncar decimales",
        "round up ceiling integer" => "redondear arriba techo entero",
        "round down floor integer" => "redondear abajo piso entero",
        "absolute value positive sign" => "valor absoluto positivo signo",
        "power raise exponent interest" => "potencia elevar exponente interés",
        "square root" => "raíz cuadrada",
        "square power" => "cuadrado potencia",
        "sign positive negative" => "signo positivo negativo",
        "random chance" => "azar aleatorio random",
        "logarithm" => "logaritmo",
        "series sequence count rows calendar range" => {
            "serie secuencia contar filas calendario rango"
        }
        "add total sum" => "sumar total suma",
        "count quantity how many rows records" => "contar cantidad cuántos filas registros",
        "average mean" => "promedio media",
        "minimum smallest first oldest" => "mínimo menor primero más antiguo",
        "maximum largest last latest" => "máximo mayor último más reciente",
        "join merge rows comma list concatenate group" => {
            "unir juntar filas coma lista concatenar agrupar"
        }
        "count quantity rows large" => "contar cantidad filas grande",
        "count distinct unique approximate" => "contar distintos únicos aproximado",
        "standard deviation statistics" => "desviación estándar estadística",
        "variance statistics" => "varianza estadística",
        "number row number duplicates paging" => "numerar número de fila duplicados paginar",
        "place position ranking tie" => "puesto posición ranking empate",
        "previous before last month compare" => "anterior previo mes pasado comparar",
        "next following compare" => "siguiente próximo comparar",
        "first initial" => "primero inicial",
        "last final" => "último final",
        "share quartiles groups divide" => "repartir cuartiles grupos dividir",
        "percentile percentage place" => "percentil porcentaje puesto",
        "cumulative distribution percentage" => "distribución acumulada porcentaje",
        "median percentile" => "mediana percentil",
        "convert change type to number text date" => {
            "convertir cambiar tipo pasar a número texto fecha"
        }
        "convert change type format date style" => "convertir cambiar tipo formato fecha estilo",
        "convert try without error validate" => "convertir intentar sin error validar",
        "convert try without error validate date" => "convertir intentar sin error validar fecha",
        "read convert language culture" => "leer convertir idioma cultura",
        "read convert language culture without error" => "leer convertir idioma cultura sin error",
        "validate is number check" => "validar es número comprobar",
        "convert number to text" => "convertir número a texto",
        "null empty replace by default zero" => "nulo vacío reemplazar por defecto cero",
        "null empty first by default" => "nulo vacío primero por defecto",
        "null divide by zero equal" => "nulo dividir entre cero iguales",
        "if condition then else choose" => "si condición if entonces elegir",
        "choose list position" => "elegir lista posición",
        "greater maximum between columns compare" => "mayor máximo entre columnas comparar",
        "smaller minimum between columns compare" => "menor mínimo entre columnas comparar",
        "read extract field json" => "leer extraer campo json",
        "read extract object list json" => "leer extraer objeto lista json",
        "rows table read json" => "filas tabla leer json",
        "validate check json" => "validar comprobar json",
        "change update edit json" => "cambiar actualizar editar json",
        "create build json object" => "crear armar json objeto",
        "create build json list" => "crear armar json lista",
        "exists field json check" => "existe campo json comprobar",
        "guid uuid unique identifier random" => "guid uuid identificador único azar",
        "last id identity inserted autonumber" => "último id identidad insertado autonumérico",
        "how many rows affected count" => "cuántas filas afectadas contar",
        "name database current" => "nombre base datos actual",
        "exists table object number" => "existe tabla objeto número",
        "name table object" => "nombre tabla objeto",
        "user login account who" => "usuario login cuenta quién",
        "computer machine host" => "equipo computadora máquina",
        "size bytes weight length" => "tamaño bytes peso largo",
        "hash fingerprint encrypt sha md5" => "hash huella cifrar sha md5",
        "error message failure catch" => "error mensaje fallo catch",
        "error code failure catch" => "error código fallo catch",
        "error line failure catch" => "error línea fallo catch",
        "error procedure failure catch" => "error procedimiento fallo catch",
        "error severity failure catch" => "error gravedad fallo catch",
        "error state failure catch" => "error estado fallo catch",
        "transaction open catch" => "transacción abierta catch",
        _ => return None,
    })
}

//! The functions of SQL Server 2022, from its reference in learn.microsoft.com.
//! Their examples were run on one: a result with a date, an account or a table is
//! only an example of it, written as the results' grid does.

use super::{Function, Group, Word, function, takes};

const TEXT: &str = "varchar or nvarchar";
const ANY: &str = "any type";
const NUMBER: &str = "int, decimal, float…";
const DATE: &str = "date, datetime, datetime2…";
const COLUMN: &str = "a column or a calculation";
const LISTED: &str = "a word from the list";

#[rustfmt::skip]
const PARTS: &[Word] = &[
    Word::new("day", "day", "dd"),
    Word::new("month", "month", "mm"),
    Word::new("year", "calendar year", "yyyy"),
    Word::new("week", "week", "wk"),
    Word::new("hour", "hour", "hh"),
    Word::new("minute", "minute", "mi"),
    Word::new("second", "second", "ss"),
    Word::new("quarter", "three months", "qq"),
    Word::new("dayofyear", "day of the year", "dy"),
    Word::new("weekday", "day of the week", "dw"),
    Word::new("millisecond", "thousandth", "ms"),
    Word::new("microsecond", "millionth", "mcs"),
    Word::new("nanosecond", "billionth", "ns"),
];

#[rustfmt::skip]
const READ_PARTS: &[Word] = &[
    Word::new("day", "day", "dd"),
    Word::new("month", "month", "mm"),
    Word::new("year", "calendar year", "yyyy"),
    Word::new("week", "week", "wk"),
    Word::new("hour", "hour", "hh"),
    Word::new("minute", "minute", "mi"),
    Word::new("second", "second", "ss"),
    Word::new("quarter", "three months", "qq"),
    Word::new("dayofyear", "day of the year", "dy"),
    Word::new("weekday", "day of the week", "dw"),
    Word::new("millisecond", "thousandth", "ms"),
    Word::new("microsecond", "millionth", "mcs"),
    Word::new("nanosecond", "billionth", "ns"),
    Word::new("iso_week", "ISO week, from Monday", "isowk"),
    Word::new("tzoffset", "time zone offset", "tz"),
];

#[rustfmt::skip]
const CUT_PARTS: &[Word] = &[
    Word::new("day", "day", "dd"),
    Word::new("month", "month", "mm"),
    Word::new("year", "calendar year", "yyyy"),
    Word::new("week", "week", "wk"),
    Word::new("hour", "hour", "hh"),
    Word::new("minute", "minute", "mi"),
    Word::new("second", "second", "ss"),
    Word::new("quarter", "three months", "qq"),
    Word::new("dayofyear", "day of the year", "dy"),
    Word::new("millisecond", "thousandth", "ms"),
    Word::new("microsecond", "millionth", "mcs"),
    Word::new("iso_week", "ISO week, from Monday", "isowk"),
];

#[rustfmt::skip]
const STRETCH_PARTS: &[Word] = &[
    Word::new("day", "day", "dd"),
    Word::new("month", "month", "mm"),
    Word::new("year", "calendar year", "yyyy"),
    Word::new("week", "week", "wk"),
    Word::new("hour", "hour", "hh"),
    Word::new("minute", "minute", "mi"),
    Word::new("second", "second", "ss"),
    Word::new("quarter", "three months", "qq"),
    Word::new("millisecond", "thousandth", "ms"),
];

#[rustfmt::skip]
const TYPES: &[Word] = &[
    Word::new("int", "whole number", ""),
    Word::new("decimal(18,2)", "number with 2 decimals", ""),
    Word::new("varchar(50)", "text", ""),
    Word::new("nvarchar(100)", "text in any alphabet", ""),
    Word::new("date", "only the date", ""),
    Word::new("datetime2", "date and time", ""),
    Word::new("time", "only the time", ""),
    Word::new("bigint", "very large whole number", ""),
    Word::new("float", "approximate number", ""),
    Word::new("money", "money", ""),
    Word::new("bit", "yes or no: 1 or 0", ""),
    Word::new("uniqueidentifier", "unique identifier", ""),
];

#[rustfmt::skip]
const HASHES: &[Word] = &[
    Word::new("'SHA2_256'", "32 bytes", ""),
    Word::new("'SHA2_512'", "64 bytes", ""),
];

/// By group, and in each the most used first.
#[rustfmt::skip]
pub(super) static FUNCTIONS: &[Function] = &[
    // Text.
    function("LEN", Group::Text, "Counts how many characters a text has.")
        .words("length size measure count letters characters")
        .parameters(&[
            takes("text", TEXT, "The text that is measured"),
        ])
        .returns("int")
        .example("SELECT LEN('Ana Ruiz  ')", "8")
        .note("It doesn't count the spaces at the end. With varchar(max) or nvarchar(max) it gives bigint."),
    function("LEFT", Group::Text, "Takes the first characters of a text.")
        .words("left start beginning first cut trim")
        .parameters(&[
            takes("text", TEXT, "Where they are taken from"),
            takes("length", "int", "How many characters"),
        ])
        .returns("varchar or nvarchar")
        .example("SELECT LEFT('Aurora Pérez', 3)", "Aur"),
    function("RIGHT", Group::Text, "Takes the last characters of a text.")
        .words("right end last cut trim")
        .parameters(&[
            takes("text", TEXT, "Where they are taken from"),
            takes("length", "int", "How many characters"),
        ])
        .returns("varchar or nvarchar")
        .example("SELECT RIGHT('FAC-0042', 4)", "0042"),
    function("SUBSTRING", Group::Text, "Takes a piece of a text from a position.")
        .words("extract part piece cut trim middle")
        .parameters(&[
            takes("text", TEXT, "Where it is taken from"),
            takes("start", "int", "Position of the first one; it starts at 1"),
            takes("length", "int", "How many characters"),
        ])
        .returns("the same type as the text")
        .example("SELECT SUBSTRING('FAC-2026-0042', 5, 4)", "2026"),
    function("CHARINDEX", Group::Text, "Looks for a text inside another and tells its position.")
        .words("search find position contains where")
        .parameters(&[
            takes("find", TEXT, "What is looked for"),
            takes("text", TEXT, "Where it is looked for"),
            takes("start", "int", "From which position to look").optional(),
        ])
        .returns("int")
        .example("SELECT CHARINDEX('@', 'ana@correo.com')", "4")
        .note("If it doesn't find it, it gives 0."),
    function("PATINDEX", Group::Text, "Looks for a pattern with wildcards and tells where it starts.")
        .words("search pattern wildcard find position")
        .parameters(&[
            takes("pattern", TEXT, "With % and brackets, as in LIKE").writes("'%pattern%'"),
            takes("text", TEXT, "Where it is looked for"),
        ])
        .returns("int")
        .example("SELECT PATINDEX('%[0-9]%', 'Factura A-1042')", "11"),
    function("REPLACE", Group::Text, "Changes a text for another every time it appears.")
        .words("replace change substitute remove delete")
        .parameters(&[
            takes("text", TEXT, "Where it is changed"),
            takes("find", TEXT, "What is removed"),
            takes("replacement", TEXT, "What is put"),
        ])
        .returns("varchar or nvarchar")
        .example("SELECT REPLACE('12.500', '.', '')", "12500"),
    function("TRIM", Group::Text, "Removes the spaces at the start and at the end.")
        .words("remove spaces clean trim blanks")
        .parameters(&[
            takes("characters FROM", TEXT, "Removes these instead of spaces").optional(),
            takes("text", TEXT, "The text that is cleaned"),
        ])
        .returns("the same type as the text")
        .signature("TRIM([{0}] {1})")
        .example("SELECT TRIM('  Ana Ruiz  ')", "Ana Ruiz")
        .since("2017"),
    function("LTRIM", Group::Text, "Removes the spaces at the start.")
        .words("remove spaces left clean blanks")
        .parameters(&[
            takes("text", TEXT, "The text that is cleaned"),
            takes("characters", TEXT, "Removes these instead of spaces. Since 2022").optional(),
        ])
        .returns("the same type as the text")
        .example("SELECT LTRIM('  Ana')", "Ana"),
    function("RTRIM", Group::Text, "Removes the spaces at the end.")
        .words("remove spaces right clean blanks")
        .parameters(&[
            takes("text", TEXT, "The text that is cleaned"),
            takes("characters", TEXT, "Removes these instead of spaces. Since 2022").optional(),
        ])
        .returns("the same type as the text")
        .example("SELECT RTRIM('Ana  ')", "Ana"),
    function("UPPER", Group::Text, "Turns a text into capital letters.")
        .words("uppercase capitals")
        .parameters(&[
            takes("text", TEXT, "The text that is changed"),
        ])
        .returns("varchar or nvarchar")
        .example("SELECT UPPER('Quito')", "QUITO"),
    function("LOWER", Group::Text, "Turns a text into small letters.")
        .words("lowercase small")
        .parameters(&[
            takes("text", TEXT, "The text that is changed"),
        ])
        .returns("varchar or nvarchar")
        .example("SELECT LOWER('ANA@CORREO.COM')", "ana@correo.com"),
    function("CONCAT", Group::Text, "Joins several values into a single text.")
        .words("join merge paste concatenate add text")
        .parameters(&[
            takes("value1", ANY, "The first one"),
            takes("value2", ANY, "The second one"),
            takes("…", ANY, "Up to 254 in all").optional(),
        ])
        .returns("varchar or nvarchar")
        .example("SELECT CONCAT('Cuota ', 3, ' de ', 12)", "Cuota 3 de 12")
        .note("A null value counts as an empty text. With + the whole result would be null.")
        .since("2012"),
    function("CONCAT_WS", Group::Text, "Joins several values with a separator between them.")
        .words("join merge paste concatenate comma separator")
        .parameters(&[
            takes("separator", TEXT, "What goes between each one").writes("', '"),
            takes("value1", ANY, "The first one"),
            takes("value2", ANY, "The second one"),
            takes("…", ANY, "Up to 254 in all").optional(),
        ])
        .returns("varchar or nvarchar")
        .example("SELECT CONCAT_WS(', ', 'Calle 8', NULL, 'Quito')", "Calle 8, Quito")
        .note("It skips the null values, without repeating the separator.")
        .since("2017"),
    function("STUFF", Group::Text, "Removes a piece and puts another text in its place.")
        .words("insert replace hide mask")
        .parameters(&[
            takes("text", TEXT, "Where it is changed"),
            takes("start", "int", "Position where it starts; the first one is 1"),
            takes("length", "int", "How many characters are removed"),
            takes("new_text", TEXT, "What is put"),
        ])
        .returns("the same type as the text")
        .example("SELECT STUFF('5512345678', 1, 6, '******')", "******5678"),
    function("FORMAT", Group::Text, "Writes a number or a date in the format you ask for.")
        .words("format date currency money thousands decimals mask")
        .parameters(&[
            takes("value", "a number or a date", "What is written"),
            takes("format", "nvarchar", ".NET pattern").writes("'dd/MM/yyyy'"),
            takes("culture", "nvarchar", "Language and country: 'es-EC'").optional(),
        ])
        .returns("nvarchar")
        .example("SELECT FORMAT(1234.5, 'N2', 'es-ES')", "1.234,50")
        .note("In queries with many rows it is slow; CONVERT is faster.")
        .since("2012"),
    function("REPLICATE", Group::Text, "Repeats a text several times.")
        .words("repeat fill zeros pad")
        .parameters(&[
            takes("text", TEXT, "What is repeated"),
            takes("times", "int", "How many times"),
        ])
        .returns("the same type as the text")
        .example("SELECT REPLICATE('0', 4)", "0000"),
    function("STRING_SPLIT", Group::Text, "Separates a text into rows.")
        .words("separate divide split comma list rows")
        .parameters(&[
            takes("text", TEXT, "What is separated"),
            takes("separator", "nvarchar(1)", "A single character").writes("','"),
            takes("enable_ordinal", "bit", "With 1 it adds the ordinal column. Since 2022").optional(),
        ])
        .returns("a table: value")
        .example("SELECT value FROM STRING_SPLIT('rojo,verde,azul', ',')", "rojo\nverde\nazul")
        .note("It also depends on the database: it needs compatibility level 130 or higher.")
        .since("2016")
        .table(),
    function("TRANSLATE", Group::Text, "Changes each character for another, one by one.")
        .words("remove accents replace characters")
        .parameters(&[
            takes("text", TEXT, "Where it is changed"),
            takes("characters", TEXT, "The ones that are changed"),
            takes("translations", TEXT, "The new ones, in the same order and number"),
        ])
        .returns("the same type as the text")
        .example("SELECT TRANSLATE('canción', 'áéíóú', 'aeiou')", "cancion")
        .since("2017"),
    function("REVERSE", Group::Text, "Turns a text back to front.")
        .words("invert backwards")
        .parameters(&[
            takes("text", TEXT, "The text that is turned"),
        ])
        .returns("varchar or nvarchar")
        .example("SELECT REVERSE('Roma')", "amoR"),
    function("SPACE", Group::Text, "Gives a number of spaces.")
        .words("spaces fill blanks pad")
        .parameters(&[
            takes("times", "int", "How many spaces"),
        ])
        .returns("varchar")
        .example("SELECT 'A' + SPACE(3) + 'B'", "A   B"),
    function("QUOTENAME", Group::Text, "Puts a name between brackets.")
        .words("brackets quotes name dynamic sql")
        .parameters(&[
            takes("name", "sysname", "Up to 128 characters"),
            takes("quote", "char(1)", "Another sign instead of brackets").optional(),
        ])
        .returns("nvarchar(258)")
        .example("SELECT QUOTENAME('Mi tabla')", "[Mi tabla]"),
    function("CHAR", Group::Text, "Gives the character that a code has.")
        .words("character code line break tab")
        .parameters(&[
            takes("code", "int", "From 0 to 255"),
        ])
        .returns("char(1)")
        .example("SELECT CHAR(65)", "A")
        .note("CHAR(10) is a line break.")
        .rare(),
    function("ASCII", Group::Text, "Gives the code of the first character.")
        .words("code character")
        .parameters(&[
            takes("text", TEXT, "It only looks at the first one"),
        ])
        .returns("int")
        .example("SELECT ASCII('A')", "65")
        .rare(),
    // Date and time.
    function("GETDATE", Group::Dates, "Gives the server's date and time.")
        .words("today now current date")
        .returns("datetime")
        .example("SELECT GETDATE()", "2026-03-14 09:26:53.157"),
    function("DATEADD", Group::Dates, "Adds time to a date, or takes it away.")
        .words("subtract add days months years due")
        .parameters(&[
            takes("part", LISTED, "Which part of the date").from(PARTS),
            takes("number", "int", "How much to add; with a minus sign, it takes away"),
            takes("date", DATE, "The date it starts from"),
        ])
        .returns("the same type as the date")
        .example("SELECT DATEADD(month, 3, '2026-01-15')", "2026-04-15 00:00:00.000")
        .note("If the date is written between quotes, it gives datetime."),
    function("DATEDIFF", Group::Dates, "Counts how much time there is between two dates.")
        .words("difference days between age overdue subtract")
        .parameters(&[
            takes("part", LISTED, "Which part of the date").from(PARTS),
            takes("start", DATE, "The first date"),
            takes("end", DATE, "The second date"),
        ])
        .returns("int")
        .example("SELECT DATEDIFF(day, '2026-01-15', '2026-02-01')", "17")
        .note("It counts changes of part: from December 31 to January 1 is already 1 year."),
    function("DATEPART", Group::Dates, "Takes a part of the date, as a number.")
        .words("extract quarter week hour part")
        .parameters(&[
            takes("part", LISTED, "Which part of the date").from(READ_PARTS),
            takes("date", DATE, "Of which date"),
        ])
        .returns("int")
        .example("SELECT DATEPART(quarter, '2026-08-20')", "3"),
    function("DATENAME", Group::Dates, "Takes a part of the date, by its name.")
        .words("name of the month day of the week")
        .parameters(&[
            takes("part", LISTED, "Which part of the date").from(READ_PARTS),
            takes("date", DATE, "Of which date"),
        ])
        .returns("nvarchar")
        .example("SET LANGUAGE Spanish;\nSELECT DATENAME(month, '2026-08-20')", "Agosto")
        .note("The name comes in the language of the connection."),
    function("YEAR", Group::Dates, "Takes the year of a date.")
        .words("year annual")
        .parameters(&[
            takes("date", DATE, "Of which date"),
        ])
        .returns("int")
        .example("SELECT YEAR('2026-08-20')", "2026"),
    function("MONTH", Group::Dates, "Takes the month of a date, from 1 to 12.")
        .words("month")
        .parameters(&[
            takes("date", DATE, "Of which date"),
        ])
        .returns("int")
        .example("SELECT MONTH('2026-08-20')", "8"),
    function("DAY", Group::Dates, "Takes the day of the month of a date.")
        .words("day")
        .parameters(&[
            takes("date", DATE, "Of which date"),
        ])
        .returns("int")
        .example("SELECT DAY('2026-08-20')", "20"),
    function("EOMONTH", Group::Dates, "Gives the last day of the month.")
        .words("end of month last day closing")
        .parameters(&[
            takes("date", "date", "Any day of that month"),
            takes("months", "int", "Months that are added before").optional(),
        ])
        .returns("date")
        .example("SELECT EOMONTH('2026-02-10')", "2026-02-28")
        .since("2012"),
    function("DATETRUNC", Group::Dates, "Cuts a date down to the start of the month, of the day…")
        .words("first day start of month truncate cut remove time")
        .parameters(&[
            takes("part", LISTED, "Which part of the date").from(CUT_PARTS),
            takes("date", DATE, "The date that is cut down"),
        ])
        .returns("the same type as the date")
        .example("SELECT DATETRUNC(month, CAST('2026-08-20' AS date))", "2026-08-01")
        .since("2022")
        .rare(),
    function("DATEFROMPARTS", Group::Dates, "Builds a date from a year, a month and a day.")
        .words("create build date numbers")
        .parameters(&[
            takes("year", "int", "The year"),
            takes("month", "int", "From 1 to 12"),
            takes("day", "int", "The day of the month"),
        ])
        .returns("date")
        .example("SELECT DATEFROMPARTS(2026, 3, 14)", "2026-03-14")
        .since("2012"),
    function("DATETIMEFROMPARTS", Group::Dates, "Builds a date with its time.")
        .words("create build date time numbers")
        .parameters(&[
            takes("year", "int", "The year"),
            takes("month", "int", "From 1 to 12"),
            takes("day", "int", "The day of the month"),
            takes("hour", "int", "From 0 to 23"),
            takes("minute", "int", "From 0 to 59"),
            takes("second", "int", "From 0 to 59"),
            takes("milliseconds", "int", "From 0 to 999"),
        ])
        .returns("datetime")
        .example("SELECT DATETIMEFROMPARTS(2026, 3, 14, 9, 30, 0, 0)", "2026-03-14 09:30:00.000")
        .since("2012")
        .rare(),
    function("DATETIMEOFFSETFROMPARTS", Group::Dates, "Builds a date with its time and its time zone offset.")
        .words("create build date time zone")
        .parameters(&[
            takes("year", "int", "The year"),
            takes("month", "int", "From 1 to 12"),
            takes("day", "int", "The day of the month"),
            takes("hour", "int", "From 0 to 23"),
            takes("minute", "int", "From 0 to 59"),
            takes("second", "int", "From 0 to 59"),
            takes("fraction", "int", "Part of the second, by the precision"),
            takes("hour_offset", "int", "Hours away from UTC"),
            takes("minute_offset", "int", "Minutes away, with the same sign"),
            takes("precision", "int", "Decimals of the second, from 0 to 7. A written number, not a column").writes("0"),
        ])
        .returns("datetimeoffset(precision)")
        .example("SELECT DATETIMEOFFSETFROMPARTS(\n  2026, 3, 14, 9, 30, 0, 0, -6, 0, 0)", "2026-03-14 09:30:00 -06:00")
        .since("2012")
        .rare(),
    function("SYSDATETIME", Group::Dates, "Gives the server's date and time, with more precision.")
        .words("today now current date precision")
        .returns("datetime2(7)")
        .example("SELECT SYSDATETIME()", "2026-03-14 09:26:53.1589793"),
    function("GETUTCDATE", Group::Dates, "Gives the date and time in UTC.")
        .words("today now universal utc")
        .returns("datetime")
        .example("SELECT GETUTCDATE()", "2026-03-14 15:26:53.157"),
    function("SYSDATETIMEOFFSET", Group::Dates, "Gives the date, the time and the time zone offset.")
        .words("today now time zone")
        .returns("datetimeoffset(7)")
        .example("SELECT SYSDATETIMEOFFSET()", "2026-03-14 09:26:53.1589793 -06:00")
        .rare(),
    function("CURRENT_TIMESTAMP", Group::Dates, "The same as GETDATE, without parentheses.")
        .words("today now current")
        .returns("datetime")
        .signature("CURRENT_TIMESTAMP")
        .example("SELECT CURRENT_TIMESTAMP", "2026-03-14 09:26:53.157"),
    function("ISDATE", Group::Dates, "Tells whether a text is a date: 1 yes, 0 no.")
        .words("validate is date check")
        .parameters(&[
            takes("text", TEXT, "What is checked"),
        ])
        .returns("int")
        .example("SELECT ISDATE('2026-02-30')", "0")
        .note("With a datetime2 value it gives 0."),
    function("DATEDIFF_BIG", Group::Dates, "Like DATEDIFF, for very large differences.")
        .words("difference milliseconds between")
        .parameters(&[
            takes("part", LISTED, "Which part of the date").from(PARTS),
            takes("start", DATE, "The first date"),
            takes("end", DATE, "The second date"),
        ])
        .returns("bigint")
        .example("SELECT DATEDIFF_BIG(ms, '2000-01-01', '2026-01-01')", "820540800000")
        .since("2016")
        .rare(),
    function("DATE_BUCKET", Group::Dates, "Groups dates into equal stretches, like every 2 weeks.")
        .words("group stretch interval fortnight")
        .parameters(&[
            takes("part", LISTED, "Which part of the date").from(STRETCH_PARTS),
            takes("number", "int", "How many parts each stretch lasts"),
            takes("date", DATE, "It doesn't take a date between quotes"),
            takes("origin", DATE, "Where they are counted from; without it, 1900-01-01").optional(),
        ])
        .returns("the same type as the date")
        .example("SELECT DATE_BUCKET(week, 2, CAST('2026-01-20' AS date))", "2026-01-12")
        .since("2022")
        .rare(),
    // Numbers.
    function("ROUND", Group::Numbers, "Rounds a number.")
        .words("round rounding truncate decimals")
        .parameters(&[
            takes("number", NUMBER, "The one that is rounded"),
            takes("digits", "int", "How many it keeps; a negative one rounds tens, hundreds…"),
            takes("truncate", "int", "With 1 it cuts instead of rounding").optional(),
        ])
        .returns("the same type as the number")
        .example("SELECT ROUND(1234.5678, 2)", "1234.5700")
        .note("A decimal keeps its digits: the ones left over become zero."),
    function("CEILING", Group::Numbers, "Rounds up, to the next whole number.")
        .words("round up ceiling integer")
        .parameters(&[
            takes("number", NUMBER, "The one that is rounded"),
        ])
        .returns("the same type as the number")
        .example("SELECT CEILING(12.1)", "13"),
    function("FLOOR", Group::Numbers, "Rounds down, to the previous whole number.")
        .words("round down floor integer")
        .parameters(&[
            takes("number", NUMBER, "The one that is rounded"),
        ])
        .returns("the same type as the number")
        .example("SELECT FLOOR(12.9)", "12"),
    function("ABS", Group::Numbers, "Takes away the minus sign.")
        .words("absolute value positive sign")
        .parameters(&[
            takes("number", NUMBER, "The number"),
        ])
        .returns("the same type as the number")
        .example("SELECT ABS(-45.30)", "45.30"),
    function("POWER", Group::Numbers, "Raises a number to a power.")
        .words("power raise exponent interest")
        .parameters(&[
            takes("number", NUMBER, "The base"),
            takes("power", NUMBER, "What it is raised to"),
        ])
        .returns("the same type as the number")
        .example("SELECT POWER(2, 10)", "1024")
        .note("With a whole base the result is whole. Write 2.0 if you want decimals."),
    function("SQRT", Group::Numbers, "Works out the square root.")
        .words("square root")
        .parameters(&[
            takes("number", "float", "It can't be negative"),
        ])
        .returns("float")
        .example("SELECT SQRT(144)", "12"),
    function("SQUARE", Group::Numbers, "Multiplies a number by itself.")
        .words("square power")
        .parameters(&[
            takes("number", "float", "The number"),
        ])
        .returns("float")
        .example("SELECT SQUARE(9)", "81")
        .rare(),
    function("SIGN", Group::Numbers, "Tells whether it is positive (1), zero (0) or negative (-1).")
        .words("sign positive negative")
        .parameters(&[
            takes("number", NUMBER, "The number"),
        ])
        .returns("the same type as the number")
        .example("SELECT SIGN(-20)", "-1"),
    function("RAND", Group::Numbers, "Gives a random number between 0 and 1.")
        .words("random chance")
        .parameters(&[
            takes("seed", "int", "With the same one, the same number always comes out").optional(),
        ])
        .returns("float")
        .example("SELECT RAND()", "0.7135919932129")
        .note("In a query it gives every row the same value.")
        .rare(),
    function("LOG", Group::Numbers, "Works out the logarithm; without a base, the natural one.")
        .words("logarithm")
        .parameters(&[
            takes("number", "float", "Greater than zero"),
            takes("base", "int", "Since 2012").optional(),
        ])
        .returns("float")
        .example("SELECT LOG(100, 10)", "2")
        .rare(),
    function("GENERATE_SERIES", Group::Numbers, "Creates rows with consecutive numbers.")
        .words("series sequence count rows calendar range")
        .parameters(&[
            takes("start", "int, bigint, decimal…", "The first one"),
            takes("end", "the same as the start", "The last one"),
            takes("step", "the same as the start", "How far apart; without it, 1").optional(),
        ])
        .returns("a table: value")
        .example("SELECT value FROM GENERATE_SERIES(1, 3)", "1\n2\n3")
        .note("It also depends on the database: it needs compatibility level 160.")
        .since("2022")
        .table()
        .rare(),
    // Totals.
    function("SUM", Group::Totals, "Adds up the values of a column.")
        .words("add total sum")
        .parameters(&[
            takes("DISTINCT", "a word", "Counts each repeated value only once").optional(),
            takes("value", NUMBER, "Which column"),
        ])
        .returns("it depends on the number")
        .signature("SUM([{0}] {1})")
        .example("SELECT SUM(Saldo)\nFROM dbo.Facturas", "786424.32")
        .note("int gives int, decimal gives decimal(38, s), money gives money. Nulls don't count."),
    function("COUNT", Group::Totals, "Counts rows.")
        .words("count quantity how many rows records")
        .parameters(&[
            takes("*", "every row", "Counts them all, also the ones with nulls"),
            takes("column", ANY, "Counts only the rows where it isn't null").instead(),
            takes("DISTINCT", "a word", "Counts each repeated value only once").optional(),
        ])
        .returns("int")
        .signature("COUNT({0} | [{2}] {1})")
        .example("SELECT COUNT(*)\nFROM dbo.Facturas", "1284")
        .note("COUNT(DISTINCT ClienteId) counts distinct customers."),
    function("AVG", Group::Totals, "Works out the average.")
        .words("average mean")
        .parameters(&[
            takes("DISTINCT", "a word", "Counts each repeated value only once").optional(),
            takes("value", NUMBER, "Which column"),
        ])
        .returns("it depends on the number")
        .signature("AVG([{0}] {1})")
        .example("SELECT AVG(Saldo)\nFROM dbo.Facturas", "612.480000")
        .note("With an int column, the average comes without decimals."),
    function("MIN", Group::Totals, "Gives the smallest value.")
        .words("minimum smallest first oldest")
        .parameters(&[
            takes("DISTINCT", "a word", "Counts each repeated value only once").optional(),
            takes("value", ANY, "Which column"),
        ])
        .returns("the same type as the value")
        .signature("MIN([{0}] {1})")
        .example("SELECT MIN(Vence)\nFROM dbo.Facturas", "2025-11-03"),
    function("MAX", Group::Totals, "Gives the largest value.")
        .words("maximum largest last latest")
        .parameters(&[
            takes("DISTINCT", "a word", "Counts each repeated value only once").optional(),
            takes("value", ANY, "Which column"),
        ])
        .returns("the same type as the value")
        .signature("MAX([{0}] {1})")
        .example("SELECT MAX(Vence)\nFROM dbo.Facturas", "2026-04-30"),
    function("STRING_AGG", Group::Totals, "Joins the texts of several rows into one.")
        .words("join merge rows comma list concatenate group")
        .parameters(&[
            takes("value", ANY, "Which column is joined"),
            takes("separator", TEXT, "What goes between each one").writes("', '"),
            takes("WITHIN GROUP (ORDER BY sorting)", COLUMN, "In which order they are joined").optional(),
        ])
        .returns("varchar or nvarchar")
        .signature("STRING_AGG({0}, {1}) [{2}]")
        .example("SELECT STRING_AGG(Nombre, ', ')\nFROM dbo.Ciudades", "Quito, Cuenca, Loja")
        .note("Over 8,000 bytes it fails: convert it to nvarchar(max) first.")
        .since("2017"),
    function("COUNT_BIG", Group::Totals, "Like COUNT, for more than 2,147 million rows.")
        .words("count quantity rows large")
        .parameters(&[
            takes("*", "every row", "Counts them all, also the ones with nulls"),
            takes("column", ANY, "Counts only the rows where it isn't null").instead(),
            takes("DISTINCT", "a word", "Counts each repeated value only once").optional(),
        ])
        .returns("bigint")
        .signature("COUNT_BIG({0} | [{2}] {1})")
        .example("SELECT COUNT_BIG(*)\nFROM dbo.Movimientos", "3104882017"),
    function("APPROX_COUNT_DISTINCT", Group::Totals, "Counts distinct values approximately, and fast.")
        .words("count distinct unique approximate")
        .parameters(&[
            takes("value", ANY, "Which column"),
        ])
        .returns("bigint")
        .example("SELECT APPROX_COUNT_DISTINCT(ClienteId)\nFROM dbo.Movimientos", "41873")
        .since("2019")
        .rare(),
    function("STDEV", Group::Totals, "Measures how far the values are from the average.")
        .words("standard deviation statistics")
        .parameters(&[
            takes("DISTINCT", "a word", "Counts each repeated value only once").optional(),
            takes("value", NUMBER, "Which column"),
        ])
        .returns("float")
        .signature("STDEV([{0}] {1})")
        .example("SELECT STDEV(Saldo)\nFROM dbo.Facturas", "284.119")
        .rare(),
    function("VAR", Group::Totals, "Works out the variance.")
        .words("variance statistics")
        .parameters(&[
            takes("DISTINCT", "a word", "Counts each repeated value only once").optional(),
            takes("value", NUMBER, "Which column"),
        ])
        .returns("float")
        .signature("VAR([{0}] {1})")
        .example("SELECT VAR(Saldo)\nFROM dbo.Facturas", "80723.6")
        .rare(),
    // Over a window.
    function("ROW_NUMBER", Group::Window, "Numbers the rows: 1, 2, 3…")
        .words("number row number duplicates paging")
        .parameters(&[
            takes("sorting", COLUMN, "In which order they are numbered"),
            takes("grouping", COLUMN, "Starts again in each group").optional(),
        ])
        .returns("bigint")
        .signature("ROW_NUMBER() OVER ([PARTITION BY {1}] ORDER BY {0})")
        .example("SELECT Numero, ROW_NUMBER()\n  OVER (ORDER BY Saldo DESC)\nFROM dbo.Facturas", "F-1042 · 1\nF-0987 · 2\nF-1100 · 3"),
    function("RANK", Group::Window, "Gives the place; ties share it and then it skips.")
        .words("place position ranking tie")
        .parameters(&[
            takes("sorting", COLUMN, "Which column rules the order"),
            takes("grouping", COLUMN, "Starts again in each group").optional(),
        ])
        .returns("bigint")
        .signature("RANK() OVER ([PARTITION BY {1}] ORDER BY {0})")
        .example("SELECT Nombre, RANK()\n  OVER (ORDER BY Puntos DESC)\nFROM dbo.Vendedores", "Ana · 1\nLuis · 1\nEva · 3"),
    function("DENSE_RANK", Group::Window, "Gives the place; ties share it and it doesn't skip.")
        .words("place position ranking tie")
        .parameters(&[
            takes("sorting", COLUMN, "Which column rules the order"),
            takes("grouping", COLUMN, "Starts again in each group").optional(),
        ])
        .returns("bigint")
        .signature("DENSE_RANK() OVER ([PARTITION BY {1}] ORDER BY {0})")
        .example("SELECT Nombre, DENSE_RANK()\n  OVER (ORDER BY Puntos DESC)\nFROM dbo.Vendedores", "Ana · 1\nLuis · 1\nEva · 2"),
    function("LAG", Group::Window, "Brings a value from an earlier row.")
        .words("previous before last month compare")
        .parameters(&[
            takes("value", COLUMN, "What is brought"),
            takes("offset", "bigint", "How many rows back; without it, 1").optional(),
            takes("default", "the same type as the value", "What to put if there is no row; without it, null").optional(),
            takes("sorting", COLUMN, "Which column rules the order"),
            takes("grouping", COLUMN, "Starts again in each group").optional(),
        ])
        .returns("the same type as the value")
        .signature("LAG({0} [, {1} [, {2}]]) OVER ([PARTITION BY {4}] ORDER BY {3})")
        .example("SELECT Mes, LAG(Total)\n  OVER (ORDER BY Mes)\nFROM dbo.Ventas", "1 · NULL\n2 · 1500\n3 · 1820")
        .since("2012"),
    function("LEAD", Group::Window, "Brings a value from a later row.")
        .words("next following compare")
        .parameters(&[
            takes("value", COLUMN, "What is brought"),
            takes("offset", "bigint", "How many rows ahead; without it, 1").optional(),
            takes("default", "the same type as the value", "What to put if there is no row; without it, null").optional(),
            takes("sorting", COLUMN, "Which column rules the order"),
            takes("grouping", COLUMN, "Starts again in each group").optional(),
        ])
        .returns("the same type as the value")
        .signature("LEAD({0} [, {1} [, {2}]]) OVER ([PARTITION BY {4}] ORDER BY {3})")
        .example("SELECT Mes, LEAD(Total)\n  OVER (ORDER BY Mes)\nFROM dbo.Ventas", "1 · 1820\n2 · 1710\n3 · NULL")
        .since("2012"),
    function("FIRST_VALUE", Group::Window, "Brings the value of the first row.")
        .words("first initial")
        .parameters(&[
            takes("value", COLUMN, "What is brought"),
            takes("sorting", COLUMN, "Which column rules the order"),
            takes("grouping", COLUMN, "Starts again in each group").optional(),
        ])
        .returns("the same type as the value")
        .signature("FIRST_VALUE({0}) OVER ([PARTITION BY {2}] ORDER BY {1})")
        .example("SELECT Mes, FIRST_VALUE(Total)\n  OVER (ORDER BY Mes)\nFROM dbo.Ventas", "1 · 1500\n2 · 1500\n3 · 1500")
        .since("2012"),
    function("LAST_VALUE", Group::Window, "Brings the value of the last row.")
        .words("last final")
        .parameters(&[
            takes("value", COLUMN, "What is brought"),
            takes("sorting", COLUMN, "Which column rules the order"),
            takes("grouping", COLUMN, "Starts again in each group").optional(),
        ])
        .returns("the same type as the value")
        .signature("LAST_VALUE({0}) OVER ([PARTITION BY {2}] ORDER BY {1} ROWS BETWEEN CURRENT ROW AND UNBOUNDED FOLLOWING)")
        .example("SELECT Mes, LAST_VALUE(Total)\n  OVER (ORDER BY Mes ROWS BETWEEN\n    CURRENT ROW AND UNBOUNDED FOLLOWING)\nFROM dbo.Ventas", "1 · 1710\n2 · 1710\n3 · 1710")
        .note("Without the ROWS part it only looks up to the current row, so it is written whole.")
        .since("2012"),
    function("NTILE", Group::Window, "Shares the rows out into even groups.")
        .words("share quartiles groups divide")
        .parameters(&[
            takes("groups", "int or bigint", "How many groups"),
            takes("sorting", COLUMN, "Which column rules the order"),
            takes("grouping", COLUMN, "Starts again in each group").optional(),
        ])
        .returns("bigint")
        .signature("NTILE({0}) OVER ([PARTITION BY {2}] ORDER BY {1})")
        .example("SELECT Nombre, NTILE(2)\n  OVER (ORDER BY Puntos DESC)\nFROM dbo.Vendedores", "Ana · 1\nLuis · 1\nEva · 2"),
    function("PERCENT_RANK", Group::Window, "Gives the place between 0 and 1.")
        .words("percentile percentage place")
        .parameters(&[
            takes("sorting", COLUMN, "Which column rules the order"),
            takes("grouping", COLUMN, "Starts again in each group").optional(),
        ])
        .returns("float(53)")
        .signature("PERCENT_RANK() OVER ([PARTITION BY {1}] ORDER BY {0})")
        .example("SELECT Nombre, PERCENT_RANK()\n  OVER (ORDER BY Puntos)\nFROM dbo.Vendedores", "Eva · 0\nAna · 0.5\nLuis · 0.5")
        .since("2012")
        .rare(),
    function("CUME_DIST", Group::Window, "Tells what part of the rows has that value or an earlier one.")
        .words("cumulative distribution percentage")
        .parameters(&[
            takes("sorting", COLUMN, "Which column rules the order"),
            takes("grouping", COLUMN, "Starts again in each group").optional(),
        ])
        .returns("float(53)")
        .signature("CUME_DIST() OVER ([PARTITION BY {1}] ORDER BY {0})")
        .example("SELECT Nombre, CUME_DIST()\n  OVER (ORDER BY Puntos)\nFROM dbo.Vendedores", "Eva · 0.3333333333333333\nAna · 1\nLuis · 1")
        .since("2012")
        .rare(),
    function("PERCENTILE_CONT", Group::Window, "Works out a percentile; with 0.5 it gives the median.")
        .words("median percentile")
        .parameters(&[
            takes("percentile", "a fixed number", "From 0.0 to 1.0").writes("0.5"),
            takes("number", NUMBER, "Which column is measured"),
            takes("grouping", COLUMN, "Starts again in each group").optional(),
        ])
        .returns("float(53)")
        .signature("PERCENTILE_CONT({0}) WITHIN GROUP (ORDER BY {1}) OVER ([PARTITION BY {2}])")
        .example("SELECT DISTINCT PERCENTILE_CONT(0.5)\n  WITHIN GROUP (ORDER BY Saldo)\n  OVER ()\nFROM dbo.Facturas", "540.25")
        .since("2012")
        .rare(),
    // Conversion.
    function("CAST", Group::Conversion, "Converts a value to another type.")
        .words("convert change type to number text date")
        .parameters(&[
            takes("value", ANY, "What is converted"),
            takes("type", LISTED, "To which type it goes").from(TYPES),
        ])
        .returns("the type you ask for")
        .signature("CAST({0} AS {1})")
        .example("SELECT CAST('125' AS int)", "125")
        .note("If it can't be converted, the query fails. TRY_CAST gives null."),
    function("CONVERT", Group::Conversion, "Converts a value and chooses how the date is written.")
        .words("convert change type format date style")
        .parameters(&[
            takes("type", LISTED, "To which type it goes").from(TYPES),
            takes("value", ANY, "What is converted"),
            takes("style", "int", "103 gives 14/03/2026 · 120 gives 2026-03-14 09:26:53").optional(),
        ])
        .returns("the type you ask for")
        .example("SELECT CONVERT(varchar(10), GETDATE(), 103)", "14/03/2026"),
    function("TRY_CAST", Group::Conversion, "Like CAST, but gives null if it can't.")
        .words("convert try without error validate")
        .parameters(&[
            takes("value", ANY, "What is converted"),
            takes("type", LISTED, "To which type it goes").from(TYPES),
        ])
        .returns("the type you ask for")
        .signature("TRY_CAST({0} AS {1})")
        .example("SELECT TRY_CAST('abc' AS int)", "NULL")
        .since("2012"),
    function("TRY_CONVERT", Group::Conversion, "Like CONVERT, but gives null if it can't.")
        .words("convert try without error validate date")
        .parameters(&[
            takes("type", LISTED, "To which type it goes").from(TYPES),
            takes("value", ANY, "What is converted"),
            takes("style", "int", "How the date is written").optional(),
        ])
        .returns("the type you ask for")
        .example("SELECT TRY_CONVERT(date, '2026-02-30')", "NULL")
        .since("2012"),
    function("PARSE", Group::Conversion, "Reads a date or a number written in a language.")
        .words("read convert language culture")
        .parameters(&[
            takes("text", "nvarchar(4000)", "What is read"),
            takes("type", LISTED, "To which type it goes").from(TYPES),
            takes("USING 'es-ES'", "nvarchar", "The language and country it is written in").optional(),
        ])
        .returns("the type you ask for")
        .signature("PARSE({0} AS {1} [{2}])")
        .example("SELECT PARSE('14/03/2026' AS date USING 'es-ES')", "2026-03-14")
        .since("2012")
        .rare(),
    function("TRY_PARSE", Group::Conversion, "Like PARSE, but gives null if it can't.")
        .words("read convert language culture without error")
        .parameters(&[
            takes("text", "nvarchar(4000)", "What is read"),
            takes("type", LISTED, "To which type it goes").from(TYPES),
            takes("USING 'es-ES'", "nvarchar", "The language and country it is written in").optional(),
        ])
        .returns("the type you ask for")
        .signature("TRY_PARSE({0} AS {1} [{2}])")
        .example("SELECT TRY_PARSE('1.234,50'\n  AS decimal(10,2) USING 'es-ES')", "1234.50")
        .since("2012")
        .rare(),
    function("ISNUMERIC", Group::Conversion, "Tells whether a text can be a number: 1 yes, 0 no.")
        .words("validate is number check")
        .parameters(&[
            takes("text", ANY, "What is checked"),
        ])
        .returns("int")
        .example("SELECT ISNUMERIC('1250')", "1")
        .note("It also gives 1 with lone signs like $ or -. TRY_CAST is safer."),
    function("STR", Group::Conversion, "Turns a number into text, aligned to the right.")
        .words("convert number to text")
        .parameters(&[
            takes("number", "float", "The number"),
            takes("width", "int", "Total width; without it, 10").optional(),
            takes("digits", "int", "Up to 16; without it, 0").optional(),
        ])
        .returns("varchar")
        .example("SELECT STR(123.456, 8, 2)", "  123.46")
        .rare(),
    // Nulls and conditions.
    function("ISNULL", Group::Nulls, "Changes a null for another value.")
        .words("null empty replace by default zero")
        .parameters(&[
            takes("value", ANY, "What can be null"),
            takes("replacement", ANY, "What is put if it is null"),
        ])
        .returns("the type of the first value")
        .example("SELECT ISNULL(NULL, 0)", "0")
        .note("If the replacement is longer than the first value, it cuts it."),
    function("COALESCE", Group::Nulls, "Gives the first one that isn't null.")
        .words("null empty first by default")
        .parameters(&[
            takes("value1", ANY, "The first one looked at"),
            takes("value2", ANY, "The next one"),
            takes("…", ANY, "As many as you need").optional(),
        ])
        .returns("the type with the highest precedence")
        .example("SELECT COALESCE(NULL, NULL, 'Correo')", "Correo"),
    function("NULLIF", Group::Nulls, "Gives null if the two values are equal.")
        .words("null divide by zero equal")
        .parameters(&[
            takes("value1", ANY, "The one that is given back"),
            takes("value2", ANY, "What it is compared with"),
        ])
        .returns("the type of the first value")
        .example("SELECT 100 / NULLIF(0, 0)", "NULL")
        .note("It is useful to avoid dividing by zero."),
    function("IIF", Group::Nulls, "Chooses between two values by a condition.")
        .words("if condition then else choose")
        .parameters(&[
            takes("condition", "a condition", "Something that is met or not"),
            takes("if_true", ANY, "What it gives if it is met"),
            takes("if_false", ANY, "What it gives if not"),
        ])
        .returns("the type with the highest precedence")
        .example("SELECT IIF(250 > 100, 'Alto', 'Bajo')", "Alto")
        .since("2012"),
    function("CHOOSE", Group::Nulls, "Chooses a value from a list by its number.")
        .words("choose list position")
        .parameters(&[
            takes("index", "int", "Which one; the first one is 1"),
            takes("value1", ANY, "The first one"),
            takes("value2", ANY, "The second one"),
            takes("…", ANY, "As many as you need").optional(),
        ])
        .returns("the type with the highest precedence")
        .example("SELECT CHOOSE(2, 'Ene', 'Feb', 'Mar')", "Feb")
        .since("2012"),
    function("GREATEST", Group::Nulls, "Gives the largest of several values of the same row.")
        .words("greater maximum between columns compare")
        .parameters(&[
            takes("value1", ANY, "The first one"),
            takes("value2", ANY, "The second one"),
            takes("…", ANY, "Up to 254 in all").optional(),
        ])
        .returns("the type with the highest precedence")
        .example("SELECT GREATEST(10, 35, 22)", "35")
        .since("2022")
        .rare(),
    function("LEAST", Group::Nulls, "Gives the smallest of several values of the same row.")
        .words("smaller minimum between columns compare")
        .parameters(&[
            takes("value1", ANY, "The first one"),
            takes("value2", ANY, "The second one"),
            takes("…", ANY, "Up to 254 in all").optional(),
        ])
        .returns("the type with the highest precedence")
        .example("SELECT LEAST(10, 35, 22)", "10")
        .since("2022")
        .rare(),
    // JSON.
    function("JSON_VALUE", Group::Json, "Takes a single value out of a JSON.")
        .words("read extract field json")
        .parameters(&[
            takes("json", "nvarchar(max)", "The JSON text"),
            takes("path", "nvarchar", "It starts with $, like '$.cliente.ciudad'").writes("'$.field'"),
        ])
        .returns("nvarchar(4000)")
        .example("SELECT JSON_VALUE('{\"cliente\":\"Ana\"}', '$.cliente')", "Ana")
        .note("For an object or a list use JSON_QUERY.")
        .since("2016"),
    function("JSON_QUERY", Group::Json, "Takes an object or a list out of a JSON.")
        .words("read extract object list json")
        .parameters(&[
            takes("json", "nvarchar(max)", "The JSON text"),
            takes("path", "nvarchar", "It starts with $, like '$.cliente.ciudad'").optional().writes("'$.field'"),
        ])
        .returns("nvarchar(max)")
        .example("SELECT JSON_QUERY('{\"tel\":[1,2]}', '$.tel')", "[1,2]")
        .since("2016"),
    function("OPENJSON", Group::Json, "Turns a JSON into rows.")
        .words("rows table read json")
        .parameters(&[
            takes("json", "nvarchar(max)", "The JSON text"),
            takes("path", "nvarchar", "It starts with $, like '$.cliente.ciudad'").optional().writes("'$.field'"),
        ])
        .returns("a table: key, value, type")
        .example("SELECT [key], value\nFROM OPENJSON('{\"id\":7,\"ciudad\":\"Loja\"}')", "id · 7\nciudad · Loja")
        .note("The database needs compatibility level 130 or higher. With WITH you choose the columns.")
        .since("2016")
        .table(),
    function("ISJSON", Group::Json, "Tells whether a text is valid JSON: 1 yes, 0 no.")
        .words("validate check json")
        .parameters(&[
            takes("text", TEXT, "What is checked"),
            takes("kind", "a word", "VALUE, ARRAY, OBJECT or SCALAR. Since 2022").optional(),
        ])
        .returns("int")
        .example("SELECT ISJSON('{\"id\":7}')", "1")
        .since("2016"),
    function("JSON_MODIFY", Group::Json, "Changes a value inside a JSON.")
        .words("change update edit json")
        .parameters(&[
            takes("json", "nvarchar(max)", "The JSON text"),
            takes("path", "nvarchar", "It starts with $, like '$.cliente.ciudad'").writes("'$.field'"),
            takes("value", ANY, "The new value"),
        ])
        .returns("nvarchar(max)")
        .example("SELECT JSON_MODIFY('{\"id\":7}', '$.id', 8)", "{\"id\":8}")
        .since("2016")
        .rare(),
    function("JSON_OBJECT", Group::Json, "Builds a JSON object.")
        .words("create build json object")
        .parameters(&[
            takes("key", "nvarchar", "The field's name, and a colon").writes("'key'"),
            takes("value", ANY, "Its value"),
            takes("…", "more keys", "Separated by commas").optional(),
        ])
        .returns("nvarchar(max)")
        .signature("JSON_OBJECT({0}: {1} [, {2}])")
        .example("SELECT JSON_OBJECT('id': 7, 'ciudad': 'Loja')", "{\"id\":7,\"ciudad\":\"Loja\"}")
        .since("2022")
        .rare(),
    function("JSON_ARRAY", Group::Json, "Builds a JSON list.")
        .words("create build json list")
        .parameters(&[
            takes("value", ANY, "The first one"),
            takes("…", ANY, "As many as you need").optional(),
        ])
        .returns("nvarchar(max)")
        .example("SELECT JSON_ARRAY(1, 'dos')", "[1,\"dos\"]")
        .since("2022")
        .rare(),
    function("JSON_PATH_EXISTS", Group::Json, "Tells whether a JSON has that field: 1 yes, 0 no.")
        .words("exists field json check")
        .parameters(&[
            takes("json", "nvarchar(max)", "The JSON text"),
            takes("path", "nvarchar", "It starts with $, like '$.cliente.ciudad'").writes("'$.field'"),
        ])
        .returns("int")
        .example("SELECT JSON_PATH_EXISTS('{\"id\":7}', '$.ciudad')", "0")
        .since("2022")
        .rare(),
    // About the system.
    function("NEWID", Group::System, "Creates a unique identifier.")
        .words("guid uuid unique identifier random")
        .returns("uniqueidentifier")
        .example("SELECT NEWID()", "6F9619FF-8B86-4D01-B42D-00CF4FC964FF"),
    function("SCOPE_IDENTITY", Group::System, "Gives the last Id your INSERT created.")
        .words("last id identity inserted autonumber")
        .returns("numeric(38,0)")
        .example("INSERT INTO dbo.Clientes (Nombre)\nVALUES ('Ana Ruiz');\nSELECT SCOPE_IDENTITY()", "1043"),
    function("@@ROWCOUNT", Group::System, "Tells how many rows the previous statement touched.")
        .words("how many rows affected count")
        .returns("int")
        .signature("@@ROWCOUNT")
        .example("UPDATE dbo.Facturas\nSET Estado = 'Vencida'\nWHERE Vence < '2026-01-01';\nSELECT @@ROWCOUNT", "12")
        .rare(),
    function("DB_NAME", Group::System, "Gives the name of the database.")
        .words("name database current")
        .parameters(&[
            takes("id", "int", "Of which database; without it, the current one").optional(),
        ])
        .returns("nvarchar(128)")
        .example("SELECT DB_NAME()", "ventas"),
    function("OBJECT_ID", Group::System, "Gives the number of a table or another object.")
        .words("exists table object number")
        .parameters(&[
            takes("name", TEXT, "With its schema").writes("'dbo.Table'"),
            takes("type", TEXT, "'U' table, 'V' view, 'P' procedure").optional(),
        ])
        .returns("int")
        .example("SELECT OBJECT_ID('dbo.Facturas', 'U')", "885578193")
        .note("It gives null if it doesn't exist."),
    function("OBJECT_NAME", Group::System, "Gives the name of an object by its number.")
        .words("name table object")
        .parameters(&[
            takes("id", "int", "The object's number"),
            takes("database_id", "int", "Of which database; without it, the current one").optional(),
        ])
        .returns("sysname")
        .example("SELECT OBJECT_NAME(885578193)", "Facturas")
        .rare(),
    function("SUSER_SNAME", Group::System, "Gives the name of the account connected.")
        .words("user login account who")
        .parameters(&[
            takes("sid", "varbinary(85)", "Of which account; without it, yours").optional(),
        ])
        .returns("nvarchar(128)")
        .example("SELECT SUSER_SNAME()", "sa"),
    function("HOST_NAME", Group::System, "Gives the name of the computer connected.")
        .words("computer machine host")
        .returns("nvarchar(128)")
        .example("SELECT HOST_NAME()", "PC-CONTA-07")
        .rare(),
    function("DATALENGTH", Group::System, "Tells how many bytes a value takes.")
        .words("size bytes weight length")
        .parameters(&[
            takes("value", ANY, "What is measured"),
        ])
        .returns("int")
        .example("SELECT DATALENGTH(N'Ana')", "6")
        .note("It counts bytes, not letters: with nvarchar there are 2 per letter."),
    function("HASHBYTES", Group::System, "Works out the hash of a value.")
        .words("hash fingerprint encrypt sha md5")
        .parameters(&[
            takes("algorithm", LISTED, "It goes between quotes").from(HASHES),
            takes("value", "varchar, nvarchar or varbinary", "What it is worked out from"),
        ])
        .returns("varbinary")
        .example("SELECT HASHBYTES('SHA2_256', 'hola')", "0xB221D9DBB083A7F33428D7C2A3C3198AE925614D70210E28716CCAA7CD4DDB79")
        .note("MD5 and SHA1 still work, but they are deprecated.")
        .rare(),
    function("ERROR_MESSAGE", Group::System, "Gives the error's message, inside CATCH.")
        .words("error message failure catch")
        .returns("nvarchar(4000)")
        .example("BEGIN TRY SELECT 1 / 0 END TRY\nBEGIN CATCH\n  SELECT ERROR_MESSAGE()\nEND CATCH", "Divide by zero error encountered.")
        .note("Outside CATCH it gives null."),
    function("ERROR_NUMBER", Group::System, "Gives the error's number, inside CATCH.")
        .words("error code failure catch")
        .returns("int")
        .example("BEGIN TRY SELECT 1 / 0 END TRY\nBEGIN CATCH\n  SELECT ERROR_NUMBER()\nEND CATCH", "8134")
        .note("Outside CATCH it gives null."),
    function("ERROR_LINE", Group::System, "Gives the error's line, inside CATCH.")
        .words("error line failure catch")
        .returns("int")
        .example("BEGIN TRY SELECT 1 / 0 END TRY\nBEGIN CATCH\n  SELECT ERROR_LINE()\nEND CATCH", "1")
        .note("Outside CATCH it gives null."),
    function("ERROR_PROCEDURE", Group::System, "Gives the procedure where it failed, inside CATCH.")
        .words("error procedure failure catch")
        .returns("nvarchar(128)")
        .example("BEGIN TRY EXEC dbo.CerrarMes END TRY\nBEGIN CATCH\n  SELECT ERROR_PROCEDURE()\nEND CATCH", "dbo.CerrarMes")
        .note("Outside CATCH it gives null.")
        .rare(),
    function("ERROR_SEVERITY", Group::System, "Gives the error's severity, inside CATCH.")
        .words("error severity failure catch")
        .returns("int")
        .example("BEGIN TRY SELECT 1 / 0 END TRY\nBEGIN CATCH\n  SELECT ERROR_SEVERITY()\nEND CATCH", "16")
        .note("Outside CATCH it gives null."),
    function("ERROR_STATE", Group::System, "Gives the error's state, inside CATCH.")
        .words("error state failure catch")
        .returns("int")
        .example("BEGIN TRY SELECT 1 / 0 END TRY\nBEGIN CATCH\n  SELECT ERROR_STATE()\nEND CATCH", "1")
        .note("Outside CATCH it gives null."),
    function("XACT_STATE", Group::System, "Tells how the transaction is: 1, 0 or -1.")
        .words("transaction open catch")
        .returns("smallint")
        .example("BEGIN TRAN;\nSELECT XACT_STATE()", "1")
        .note("1: open, and it can be committed. 0: there is none. -1: it can only be undone."),
];

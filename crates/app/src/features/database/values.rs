//! A column's value as the text SQL Server Management Studio shows.

use gentle_core::usage::time::{civil_from_days, days_from_civil};
use mssql_tds::datatypes::column_values::{ColumnValues, SqlTime};

/// `None` is `NULL`.
pub fn text(value: ColumnValues) -> Option<String> {
    Some(match value {
        ColumnValues::Null => return None,
        ColumnValues::Bit(value) => u8::from(value).to_string(),
        ColumnValues::TinyInt(value) => value.to_string(),
        ColumnValues::SmallInt(value) => value.to_string(),
        ColumnValues::Int(value) => value.to_string(),
        ColumnValues::BigInt(value) => value.to_string(),
        ColumnValues::Real(value) => real(value),
        ColumnValues::Float(value) => {
            scientific(value.abs(), value.to_string(), || format!("{value:E}"))
        }
        ColumnValues::Decimal(value) | ColumnValues::Numeric(value) => value.to_string(),
        // The low half is unsigned.
        ColumnValues::Money(value) => {
            money((i64::from(value.msb_part) << 32) | i64::from(value.lsb_part as u32))
        }
        ColumnValues::SmallMoney(value) => money(value.int_val.into()),
        ColumnValues::Uuid(value) => value.to_string().to_uppercase(),
        ColumnValues::Bytes(bytes) => hex(&bytes),
        ColumnValues::String(value) => value.to_utf8_string(),
        // Not the driver's `as_string`: it panics on what isn't valid.
        ColumnValues::Xml(value) => {
            let units = value.bytes.as_chunks::<2>().0.iter();
            let text = String::from_utf16_lossy(
                &units
                    .map(|unit| u16::from_le_bytes(*unit))
                    .collect::<Vec<_>>(),
            );
            text.strip_prefix('\u{feff}')
                .map(str::to_owned)
                .unwrap_or(text)
        }
        ColumnValues::Json(value) => String::from_utf8_lossy(&value.bytes).into_owned(),
        ColumnValues::Vector(value) => {
            let values = value.as_f32().unwrap_or_default().iter();
            format!(
                "[{}]",
                values.map(|v| real(*v)).collect::<Vec<_>>().join(",")
            )
        }
        ColumnValues::Date(value) => date(year_one() + i64::from(value.get_days())),
        ColumnValues::Time(value) => time(&value),
        ColumnValues::DateTime2(value) => format!(
            "{} {}",
            date(year_one() + i64::from(value.days)),
            time(&value.time)
        ),
        ColumnValues::DateTimeOffset(value) => {
            // Sent in UTC (MS-TDS; the driver leaves it so), shown in its own offset.
            let offset = i64::from(value.offset);
            let utc = value.datetime2.time.time_nanoseconds as i64;
            let local = utc + offset * 60 * SECOND;
            let days = i64::from(value.datetime2.days) + local.div_euclid(DAY);
            format!(
                "{} {} {}{:02}:{:02}",
                date(year_one() + days),
                time(&SqlTime {
                    time_nanoseconds: local.rem_euclid(DAY) as u64,
                    scale: value.datetime2.time.scale,
                }),
                if offset < 0 { '-' } else { '+' },
                offset.abs() / 60,
                offset.abs() % 60,
            )
        }
        ColumnValues::DateTime(value) => {
            // 1/300 of a second, rounded to the millisecond: .000, .003, .007.
            let milliseconds = (u64::from(value.time) * 10 + 1) / 3;
            format!(
                "{} {}",
                date(year_1900() + i64::from(value.days)),
                time(&SqlTime {
                    time_nanoseconds: milliseconds * (SECOND as u64 / 1_000),
                    scale: 3,
                })
            )
        }
        ColumnValues::SmallDateTime(value) => format!(
            "{} {:02}:{:02}:00",
            date(year_1900() + i64::from(value.days)),
            value.time / 60,
            value.time % 60
        ),
    })
}

/// In the unit of the driver's `time_nanoseconds`: despite its name, 100 ns.
const SECOND: i64 = 10_000_000;
const DAY: i64 = 86_400 * SECOND;

fn year_one() -> i64 {
    days_from_civil(1, 1, 1)
}

fn year_1900() -> i64 {
    days_from_civil(1900, 1, 1)
}

/// `days` since 1970-01-01.
fn date(days: i64) -> String {
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// With exactly `scale` fractional digits.
fn time(value: &SqlTime) -> String {
    let seconds = value.time_nanoseconds / SECOND as u64;
    let fraction = format!("{:07}", value.time_nanoseconds % SECOND as u64);
    let digits = usize::from(value.scale.min(7));
    let point = if digits > 0 { "." } else { "" };
    format!(
        "{:02}:{:02}:{:02}{point}{}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        &fraction[..digits]
    )
}

/// Ten-thousandths, exact.
fn money(value: i64) -> String {
    let sign = if value < 0 { "-" } else { "" };
    let value = value.unsigned_abs();
    format!("{sign}{}.{:04}", value / 10_000, value % 10_000)
}

fn real(value: f32) -> String {
    scientific(f64::from(value).abs(), value.to_string(), || {
        format!("{value:E}")
    })
}

/// The shortest text that reads back the same: `plain`, or `exponent` where
/// `plain` would be mostly zeros.
fn scientific(size: f64, plain: String, exponent: impl FnOnce() -> String) -> String {
    if size == 0.0 || (1e-5..1e15).contains(&size) {
        return plain;
    }
    let text = exponent();
    match text.split_once('E') {
        Some((digits, power)) if !power.starts_with('-') => format!("{digits}E+{power}"),
        _ => text,
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut text = String::with_capacity(2 + bytes.len() * 2);
    text.push_str("0x");
    for byte in bytes {
        text.push(DIGITS[usize::from(byte >> 4)].into());
        text.push(DIGITS[usize::from(byte & 15)].into());
    }
    text
}

#[cfg(test)]
mod tests {
    use mssql_tds::datatypes::column_values::{
        SqlDate, SqlDateTime, SqlDateTime2, SqlDateTimeOffset, SqlMoney, SqlSmallDateTime,
        SqlSmallMoney, SqlXml,
    };
    use mssql_tds::datatypes::decoder::DecimalParts;
    use mssql_tds::datatypes::sql_json::SqlJson;
    use mssql_tds::datatypes::sql_string::SqlString;
    use mssql_tds::datatypes::sql_vector::SqlVector;

    use super::*;

    fn check(cases: impl IntoIterator<Item = (ColumnValues, &'static str)>) {
        for (value, expected) in cases {
            assert_eq!(text(value.clone()).as_deref(), Some(expected), "{value:?}");
        }
    }

    /// 0001-01-01 to 2024-01-31, and 1900-01-01 to it.
    const DAYS: u32 = 738_915;
    const DAYS_1900: u16 = 45_320;

    /// As the driver decodes it: in ticks of 100 ns.
    fn time(hour: u64, minute: u64, second: u64, nanoseconds: u64, scale: u8) -> SqlTime {
        SqlTime {
            time_nanoseconds: ((hour * 60 + minute) * 60 + second) * 10_000_000 + nanoseconds / 100,
            scale,
        }
    }

    #[test]
    fn numbers() {
        check([
            (ColumnValues::Bit(true), "1"),
            (ColumnValues::Bit(false), "0"),
            (ColumnValues::TinyInt(255), "255"),
            (ColumnValues::SmallInt(-32_768), "-32768"),
            (ColumnValues::Int(i32::MIN), "-2147483648"),
            (ColumnValues::BigInt(i64::MIN), "-9223372036854775808"),
            (ColumnValues::Real(0.1), "0.1"),
            (ColumnValues::Real(3.4e38), "3.4E+38"),
            (ColumnValues::Float(1.0), "1"),
            (ColumnValues::Float(-0.1), "-0.1"),
            (ColumnValues::Float(1.0 / 3.0), "0.3333333333333333"),
            (ColumnValues::Float(1e300), "1E+300"),
            (ColumnValues::Float(1.5e-9), "1.5E-9"),
            (
                ColumnValues::Decimal(DecimalParts::new(false, 38, 4, 10u128.pow(38) - 1)),
                "-9999999999999999999999999999999999.9999",
            ),
            (
                ColumnValues::Numeric(DecimalParts::new(true, 5, 3, 5)),
                "0.005",
            ),
        ]);
    }

    #[test]
    fn money_is_exact() {
        // The wire's two halves: the low one is unsigned.
        let money =
            |value: i64| ColumnValues::Money(SqlMoney::from((value as i32, (value >> 32) as i32)));
        check([
            (money(i64::MAX), "922337203685477.5807"),
            (money(i64::MIN), "-922337203685477.5808"),
            (money(4_000_000_000), "400000.0000"),
            (money(-1), "-0.0001"),
            (
                ColumnValues::SmallMoney(SqlSmallMoney::from(-2_147_483_648)),
                "-214748.3648",
            ),
        ]);
    }

    #[test]
    fn dates_and_times() {
        let datetime = |days, time| ColumnValues::DateTime(SqlDateTime { days, time });
        let ticks = ((10 * 60 + 20) * 60 + 30) * 300;
        check([
            (
                ColumnValues::Date(SqlDate::create(DAYS).unwrap()),
                "2024-01-31",
            ),
            (
                ColumnValues::Date(SqlDate::create(0).unwrap()),
                "0001-01-01",
            ),
            (
                ColumnValues::Date(SqlDate::create(3_652_058).unwrap()),
                "9999-12-31",
            ),
            (ColumnValues::Time(time(1, 2, 3, 0, 0)), "01:02:03"),
            (
                ColumnValues::Time(time(1, 2, 3, 4_500_000, 3)),
                "01:02:03.004",
            ),
            (
                ColumnValues::Time(time(23, 59, 59, 999_999_900, 7)),
                "23:59:59.9999999",
            ),
            (
                datetime(i32::from(DAYS_1900), ticks),
                "2024-01-31 10:20:30.000",
            ),
            (
                datetime(i32::from(DAYS_1900), ticks + 1),
                "2024-01-31 10:20:30.003",
            ),
            (
                datetime(i32::from(DAYS_1900), ticks + 2),
                "2024-01-31 10:20:30.007",
            ),
            (
                datetime(i32::from(DAYS_1900), ticks + 299),
                "2024-01-31 10:20:30.997",
            ),
            (datetime(-53_690, 0), "1753-01-01 00:00:00.000"),
            (
                ColumnValues::SmallDateTime(SqlSmallDateTime {
                    days: DAYS_1900,
                    time: 10 * 60 + 20,
                }),
                "2024-01-31 10:20:00",
            ),
            (
                ColumnValues::DateTime2(SqlDateTime2 {
                    days: DAYS,
                    time: time(10, 20, 30, 120_000_000, 2),
                }),
                "2024-01-31 10:20:30.12",
            ),
        ]);
    }

    #[test]
    fn a_datetimeoffset_is_shown_in_its_own_offset() {
        let utc = |hour, minute, offset, scale| {
            ColumnValues::DateTimeOffset(SqlDateTimeOffset {
                datetime2: SqlDateTime2 {
                    days: DAYS,
                    time: time(hour, minute, 0, 0, scale),
                },
                offset,
            })
        };
        check([
            (utc(8, 20, 120, 0), "2024-01-31 10:20:00 +02:00"),
            (utc(23, 30, 120, 3), "2024-02-01 01:30:00.000 +02:00"),
            (utc(1, 0, -330, 0), "2024-01-30 19:30:00 -05:30"),
            (utc(1, 0, -30, 0), "2024-01-31 00:30:00 -00:30"),
        ]);
    }

    #[test]
    fn text_binary_and_documents() {
        assert_eq!(text(ColumnValues::Null), None);
        let mut xml = SqlXml::from("\u{feff}<a>ñ</a>".to_owned());
        check([
            (
                ColumnValues::String(SqlString::from_utf8_string("añ😀".into())),
                "añ😀",
            ),
            (
                ColumnValues::String(SqlString::from_utf8_string(String::new())),
                "",
            ),
            (ColumnValues::Bytes(vec![0, 0xab, 0x1f]), "0x00AB1F"),
            (ColumnValues::Bytes(Vec::new()), "0x"),
            (
                ColumnValues::Uuid("6f9619ff-8b86-d011-b42d-00c04fc964ff".parse().unwrap()),
                "6F9619FF-8B86-D011-B42D-00C04FC964FF",
            ),
            (ColumnValues::Xml(xml.clone()), "<a>ñ</a>"),
            (
                ColumnValues::Json(SqlJson::new(b"{\"a\":1}".to_vec())),
                "{\"a\":1}",
            ),
            (
                ColumnValues::Vector(SqlVector::try_from_f32(vec![1.0, -2.5]).unwrap()),
                "[1,-2.5]",
            ),
        ]);
        // What the driver's own conversions panic on.
        xml.bytes = vec![b'a', 0, 0x00, 0xd8, b'b'];
        assert_eq!(text(ColumnValues::Xml(xml)).unwrap(), "a\u{fffd}");
        assert_eq!(
            text(ColumnValues::Json(SqlJson::new(vec![b'"', 0xff]))).unwrap(),
            "\"\u{fffd}"
        );
    }
}

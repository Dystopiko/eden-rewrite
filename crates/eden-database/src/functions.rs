use diesel::{
    define_sql_function,
    sql_types::{Double, Integer, Nullable, Timestamptz},
};

define_sql_function! {
    /// PostgreSQL's [`coalesce`](https://www.postgresql.org/docs/19/functions-conditional.html#FUNCTIONS-COALESCE-NVL-IFNULL).
    ///
    /// Unlike in PostgreSQL, this function only accepts timestamps.
    fn coalesce(arg0: Nullable<Timestamptz>, arg1: Timestamptz) -> Timestamptz;
}

define_sql_function! {
    /// PostgreSQL's [`make_interval()`](https://www.postgresql.org/docs/current/functions-datetime.html).
    fn make_interval(
        years: Integer,
        months: Integer,
        weeks: Integer,
        days: Integer,
        hours: Integer,
        mins: Integer,
        secs: Double,
    ) -> Interval;
}

/// Builds an interval of `secs` seconds.
///
/// Alias to [`make_interval`] but it only requires `secs` argument.
#[diesel::dsl::auto_type]
pub fn interval_secs(secs: f64) -> _ {
    make_interval(0_i32, 0_i32, 0_i32, 0_i32, 0_i32, 0_i32, secs)
}

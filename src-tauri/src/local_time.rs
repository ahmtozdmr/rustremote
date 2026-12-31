//! The local time of this computer.
//!
//! On Windows the system itself is asked how far local time is from UTC, so no
//! copy of the time zone rules has to be shipped with the app, and a time zone
//! changed in the Windows settings or by an update counts at once.

use jiff::{Timestamp, ZonedDateTime};

/// Now, in local time.
pub fn now() -> ZonedDateTime {
    at(Timestamp::now())
}

/// `time` in local time, with the offset that applied at that moment.
#[cfg(not(windows))]
pub fn at(time: Timestamp) -> ZonedDateTime {
    time.to_zoned_datetime(jiff::tz::TimeZone::system())
}

/// `time` in local time, with the offset that applied at that moment. UTC if
/// Windows cannot say.
#[cfg(windows)]
pub fn at(time: Timestamp) -> ZonedDateTime {
    use jiff::tz::TimeZone;
    let zone = windows_offset(time).map_or(TimeZone::UTC, TimeZone::fixed);
    time.to_zoned_datetime(zone)
}

#[cfg(windows)]
fn windows_offset(time: Timestamp) -> Option<jiff::tz::Offset> {
    use jiff::civil::DateTime;
    use jiff::tz::{Offset, TimeZone};
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::System::Time::{
        GetTimeZoneInformationForYear, SystemTimeToTzSpecificLocalTime, TIME_ZONE_INFORMATION,
    };

    let utc = time.to_zoned_datetime(TimeZone::UTC).datetime();
    let asked = SYSTEMTIME {
        wYear: utc.year().try_into().ok()?,
        wMonth: utc.month().try_into().ok()?,
        wDay: utc.day().try_into().ok()?,
        wHour: utc.hour().try_into().ok()?,
        wMinute: utc.minute().try_into().ok()?,
        wSecond: utc.second().try_into().ok()?,
        ..SYSTEMTIME::default()
    };
    let mut rules = TIME_ZONE_INFORMATION::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: all structures live through the calls. The first fills in `rules`
    // for the time zone that is set (`None`), the second reads `rules` and
    // `asked` and fills in `local`.
    unsafe {
        GetTimeZoneInformationForYear(asked.wYear, None, &mut rules).ok()?;
        SystemTimeToTzSpecificLocalTime(Some(&rules), &asked, &mut local).ok()?;
    }
    let local = DateTime::new(
        local.wYear.try_into().ok()?,
        local.wMonth.try_into().ok()?,
        local.wDay.try_into().ok()?,
        local.wHour.try_into().ok()?,
        local.wMinute.try_into().ok()?,
        local.wSecond.try_into().ok()?,
        0,
    )
    .ok()?;
    let utc = utc.with().subsec_nanosecond(0).build().ok()?;
    let seconds = local.duration_since(utc).as_secs();
    Offset::from_seconds(seconds.try_into().ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_time_is_the_same_moment() {
        // One in winter, one in summer, one between two seconds.
        for ms in [1_767_225_600_000, 1_782_864_000_000, 1_782_864_000_987] {
            let time = Timestamp::from_millisecond(ms).unwrap();
            assert_eq!(at(time).timestamp(), time);
        }
    }
}

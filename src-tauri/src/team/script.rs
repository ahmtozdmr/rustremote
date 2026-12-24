//! Script that sets up the folders of a list on an SFTP server, so that the
//! server itself keeps everybody but the administrators from changing the list.

use std::collections::BTreeSet;

use crate::error::{AppError, AppResult};

const HEAD: &str = "#!/bin/sh
# RustRemote: folders of a team list. Run as root on the SFTP server.
# It can be run again after somebody was added or has left.
set -eu
";

const BODY: &str = r#"
if [ -d "$ROOT" ] && ls -A "$ROOT" | grep -qvxE 'liste|istekler'; then
  echo "$ROOT holds other files. Choose a folder that is only for the list." >&2
  exit 1
fi
for user in $ADMINS $MEMBERS; do
  id "$user" >/dev/null || { echo "There is no account $user." >&2; exit 1; }
done
for group in "$ADMIN_GROUP" "$TEAM_GROUP"; do
  getent group "$group" >/dev/null || groupadd "$group"
done
# Exactly these accounts; whoever is not named here any more is out.
gpasswd -M "$(echo $ADMINS | tr ' ' ',')" "$ADMIN_GROUP"
gpasswd -M "$(echo $ADMINS $MEMBERS | tr ' ' ',')" "$TEAM_GROUP"

mkdir -p "$ROOT/liste" "$ROOT/istekler"
chown "root:$TEAM_GROUP" "$ROOT" "$ROOT/istekler"
chmod 0750 "$ROOT" "$ROOT/istekler"
# The team reads, administrators add files, and nobody removes those of others.
chown "root:$ADMIN_GROUP" "$ROOT/liste"
chmod 3775 "$ROOT/liste"
find "$ROOT/liste" -type f -exec chgrp "$ADMIN_GROUP" {} + -exec chmod 0644 {} +
# Everybody writes into a folder of their own, which the administrators read.
for user in $ADMINS $MEMBERS; do
  mkdir -p "$ROOT/istekler/$user"
  chown "$user:$ADMIN_GROUP" "$ROOT/istekler/$user"
  chmod 2770 "$ROOT/istekler/$user"
done
echo "Done: $ROOT"
"#;

/// The accounts in `text`, separated by spaces, commas or lines.
fn accounts(text: &str) -> AppResult<Vec<String>> {
    let mut known = BTreeSet::new();
    let names = text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'));
    let mut out = Vec::new();
    for name in names.filter(|name| !name.is_empty()) {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '@');
        if name.starts_with(['-', '.']) || !name.chars().all(plain) {
            return Err(AppError::TeamAccount(name.to_owned()));
        }
        if known.insert(name.to_owned()) {
            out.push(name.to_owned());
        }
    }
    Ok(out)
}

/// The script for the folder `root` of the server.
pub fn server_script(root: &str, admins: &str, members: &str) -> AppResult<String> {
    let root = root.trim().trim_end_matches('/');
    let parts: Vec<&str> = root.split('/').skip(1).collect();
    // `/srv` or `/home` themselves must not become the folder of the list.
    let fine = |part: &&str| !part.is_empty() && *part != "." && *part != "..";
    if !root.starts_with('/')
        || parts.len() < 2
        || !parts.iter().all(fine)
        || root.chars().any(char::is_control)
    {
        return Err(AppError::TeamServerFolder);
    }
    let admins = accounts(admins)?;
    if admins.is_empty() {
        return Err(AppError::TeamAccount(String::new()));
    }
    let mut members = accounts(members)?;
    members.retain(|name| !admins.contains(name));
    Ok(format!(
        "{HEAD}\nROOT='{}'\nADMINS='{}'\nMEMBERS='{}'\nADMIN_GROUP='rustremote-admin'\nTEAM_GROUP='rustremote-team'\n{BODY}",
        root.replace('\'', r"'\''"),
        admins.join(" "),
        members.join(" "),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_typed_can_run_on_the_server() {
        let script = server_script("/srv/it's $(reboot)/", "ali, veli", "ayse\nali").unwrap();
        assert!(script.contains(r"ROOT='/srv/it'\''s $(reboot)'"));
        assert!(script.contains("ADMINS='ali veli'\nMEMBERS='ayse'"));
        for bad in ["a'b", "$(x)", "a;b c`d`", "-M", "a|b", "FIRMA\\ali", ".."] {
            assert!(server_script("/srv/list", bad, "").is_err(), "{bad}");
            assert!(server_script("/srv/list", "ali", bad).is_err(), "{bad}");
        }
        for root in [
            "",
            "/",
            "/srv",
            "/srv/",
            "srv/list",
            "/srv/../etc",
            "/srv//x",
        ] {
            assert!(server_script(root, "ali", "").is_err(), "{root}");
        }
        assert!(server_script("/srv/list", " , ", "ali").is_err());
    }
}

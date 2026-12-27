//! Reads `ip, host, protocol, user, password` tables from Excel and CSV files
//! for the device password list.
//!
//! Cells live in zeroizing memory, and no error, column label or skipped row
//! ever carries the text of a data cell: until the columns are mapped, any of
//! them may be a password. (The decompression buffers inside the Excel reader
//! are freed but not wiped.)

use std::io::Cursor;

use calamine::{
    open_workbook_auto_from_rs, Data, Dimensions, Range, Reader, Sheets, Xls, XlsError, Xlsx,
    XlsxError,
};
use rustremote_core::device_passwords::{Address, DeviceLogin, DeviceLoginError, LoginProtocol};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::csv::{decode_text, parse_records};
use crate::error::ImportError;

/// Rows searched for the header; many sheets start with a title.
const HEADER_ROWS: usize = 20;
/// Columns behind this one are not looked at.
const MAX_COLUMNS: usize = 100;
/// Rows behind this one are not looked at.
const MAX_ROWS: usize = 100_000;

#[derive(Default)]
struct Cell {
    text: Zeroizing<String>,
    /// Stored as a number: leading zeros would be gone.
    number: bool,
    /// A date, an error or another value that is not what the sheet shows.
    unusable: bool,
}

impl Cell {
    fn new(text: String) -> Self {
        Self {
            text: Zeroizing::new(text),
            ..Self::default()
        }
    }

    fn excel(value: Data) -> Self {
        match value {
            Data::String(text) => Self::new(text),
            Data::Int(value) => Self::number(value.to_string()),
            Data::Float(value) => Self::number(value.to_string()),
            Data::Empty => Self::default(),
            _ => Self {
                unusable: true,
                ..Self::default()
            },
        }
    }

    fn number(text: String) -> Self {
        Self {
            number: true,
            ..Self::new(text)
        }
    }

    fn is_empty(&self) -> bool {
        !self.unusable && self.text.trim().is_empty()
    }
}

struct Row {
    /// Row number as shown by Excel, or line of the CSV file.
    line: usize,
    cells: Vec<Cell>,
}

/// Which column holds what.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ColumnMap {
    /// IP address.
    pub ip: Option<usize>,
    /// Host name.
    pub host: Option<usize>,
    /// Protocol.
    pub protocol: Option<usize>,
    /// User name.
    pub username: Option<usize>,
    /// Password.
    pub password: Option<usize>,
    /// Purpose of every row when there is no protocol column.
    pub all: Option<LoginProtocol>,
}

/// A table column offered for mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// Its letter in Excel.
    pub letter: String,
    /// Its header; `None` when the table has no header that is recognized.
    pub title: Option<String>,
    /// Cells with content below the header.
    pub filled: usize,
}

/// A sheet of the file.
pub struct DeviceTable {
    /// All sheets of the file; empty for CSV.
    pub sheets: Vec<String>,
    /// The sheet that was read.
    pub sheet: Option<String>,
    rows: Vec<Row>,
    header: Option<usize>,
}

/// Why a row is left out. Never carries cell text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// Neither an address nor a host name.
    NoAddress,
    /// The address is not one address or name.
    BadAddress,
    /// No password.
    NoPassword,
    /// A protocol the list does not know. Taking it for "all connections"
    /// would send the password to the wrong service.
    UnknownProtocol,
    /// The user or password cell is a date, a formula error or the like.
    Unusable,
}

/// A usable row.
pub struct DeviceRow {
    /// Row number in the file.
    pub line: usize,
    /// The login, with an identifier of its own.
    pub login: DeviceLogin,
    /// Password, exactly as in the cell.
    pub password: Zeroizing<String>,
    /// The password is stored as a number, so leading zeros would be lost.
    pub number: bool,
    /// The password starts or ends with white space.
    pub spaces: bool,
}

/// Rows of a mapped table.
#[derive(Default)]
pub struct DeviceRows {
    /// Rows that can be stored.
    pub rows: Vec<DeviceRow>,
    /// Row numbers that cannot, and why.
    pub skipped: Vec<(usize, SkipReason)>,
}

/// Read an Excel (`.xlsx`, `.xls`) or CSV file. `sheet` defaults to the first
/// one that has a recognizable header.
pub fn read_device_table(bytes: &[u8], sheet: Option<&str>) -> Result<DeviceTable, ImportError> {
    let excel = bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"\xD0\xCF\x11\xE0");
    if excel {
        return read_excel(bytes, sheet);
    }
    let text = Zeroizing::new(decode_text(bytes));
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let rows = parse_records(text, delimiter(text))?
        .into_iter()
        .take(MAX_ROWS)
        .map(|(line, cells)| Row {
            line,
            cells: cells.into_iter().take(MAX_COLUMNS).map(Cell::new).collect(),
        })
        .collect();
    Ok(DeviceTable::new(Vec::new(), None, rows))
}

/// The separator found most often in the first lines.
fn delimiter(text: &str) -> char {
    let count = |c: char| {
        let head = text.lines().take(HEADER_ROWS);
        head.map(|line| line.matches(c).count()).sum::<usize>()
    };
    let mut best = ',';
    for c in [';', '\t'] {
        if count(c) > count(best) {
            best = c;
        }
    }
    best
}

/// Open the workbook. The reader's own messages may quote the file, so only
/// the kind of an error is kept.
fn open_excel(bytes: &[u8]) -> Result<Sheets<Cursor<&[u8]>>, ImportError> {
    let book = Cursor::new(bytes);
    // The new formats keep an encrypted workbook in a container of the old one.
    if matches!(Xlsx::new(book.clone()), Err(XlsxError::Password))
        || matches!(Xls::new(book.clone()), Err(XlsError::Password))
    {
        return Err(ImportError::ProtectedFile);
    }
    open_workbook_auto_from_rs(book).map_err(|_| ImportError::Spreadsheet)
}

fn read_excel(bytes: &[u8], sheet: Option<&str>) -> Result<DeviceTable, ImportError> {
    let mut book = open_excel(bytes)?;
    let sheets = book.sheet_names();
    let mut read = |name: &str| -> Result<DeviceTable, ImportError> {
        let range = book
            .worksheet_range(name)
            .map_err(|_| ImportError::Spreadsheet)?;
        // Without the merged areas only their first row has the value.
        let merged = match &mut book {
            Sheets::Xlsx(book) => book.merge_cells_by_sheet_name(name).unwrap_or_default(),
            Sheets::Xls(book) => book.merge_cells_by_sheet_name(name).unwrap_or_default(),
            _ => Vec::new(),
        };
        let rows = excel_rows(range, &merged);
        Ok(DeviceTable::new(
            sheets.clone(),
            Some(name.to_owned()),
            rows,
        ))
    };
    if let Some(name) = sheet {
        return read(name);
    }
    let mut first = None;
    for name in &sheets {
        // A chart sheet or a broken sheet does not hide the others.
        let Ok(table) = read(name) else { continue };
        if table.header.is_some() {
            return Ok(table);
        }
        if first.is_none() && !table.rows.is_empty() {
            first = Some(table);
        }
    }
    first.ok_or(ImportError::Spreadsheet)
}

fn excel_rows(mut range: Range<Data>, merged: &[Dimensions]) -> Vec<Row> {
    let (Some((top, left)), (height, width)) = (range.start(), range.get_size()) else {
        return Vec::new();
    };
    let left = left as usize;
    if left >= MAX_COLUMNS {
        return Vec::new();
    }
    let (height, width) = (height.min(MAX_ROWS), width.min(MAX_COLUMNS - left));
    let mut rows: Vec<Row> = (0..height)
        .map(|r| Row {
            line: top as usize + r + 1,
            // Columns keep the position they have in the sheet.
            cells: (0..left)
                .map(|_| Cell::default())
                .chain(
                    range[r][..width]
                        .iter_mut()
                        .map(|v| Cell::excel(std::mem::take(v))),
                )
                .collect(),
        })
        .collect();
    for area in merged {
        // Only down a column: several rows share one address or password.
        let column = area.start.1 as usize;
        let index = |row: u32| (row as usize).checked_sub(top as usize);
        let (Some(from), Some(to)) = (index(area.start.0), index(area.end.0)) else {
            continue;
        };
        let Some(source) = rows.get(from).and_then(|row| row.cells.get(column)) else {
            continue;
        };
        let (text, number, unusable) = (source.text.clone(), source.number, source.unusable);
        for row in rows.iter_mut().take(to + 1).skip(from + 1) {
            if let Some(cell) = row.cells.get_mut(column).filter(|c| c.is_empty()) {
                *cell = Cell {
                    text: text.clone(),
                    number,
                    unusable,
                };
            }
        }
    }
    rows
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Ip,
    Host,
    Protocol,
    Username,
    Password,
}

/// Lower case without accents, so `ŞİFRE` and `Sifre` are equal.
fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| *c != '\u{307}')
        .map(|c| match c {
            'ı' => 'i',
            'ş' => 's',
            'ç' => 'c',
            'ğ' => 'g',
            'ü' => 'u',
            'ö' | 'ó' | 'õ' | 'ô' => 'o',
            'á' | 'â' | 'ã' | 'ä' | 'à' => 'a',
            'é' | 'è' | 'ê' => 'e',
            'í' => 'i',
            'ú' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// What a column with this header holds; `sure` leaves out vague words.
fn field_of(title: &str, sure: bool) -> Option<Field> {
    let title = plain(title);
    let words: Vec<&str> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let any = |list: &[&str]| words.iter().any(|w| list.contains(w));
    if any(&[
        "password",
        "passwd",
        "pass",
        "pwd",
        "parola",
        "parolasi",
        "sifre",
        "sifresi",
        "passwort",
        "kennwort",
        "contrasena",
        "clave",
        "passe",
        "mdp",
        "senha",
    ]) {
        return Some(Field::Password);
    }
    if any(&[
        "user",
        "username",
        "kullanici",
        "kullaniciadi",
        "login",
        "account",
        "hesap",
        "benutzer",
        "benutzername",
        "usuario",
        "utilisateur",
    ]) {
        return Some(Field::Username);
    }
    if any(&[
        "protokol",
        "protocol",
        "protokoll",
        "protocolo",
        "protocole",
    ]) {
        return Some(Field::Protocol);
    }
    if any(&[
        "ip",
        "ipv4",
        "ipv6",
        "adres",
        "adresi",
        "address",
        "adresse",
        "direccion",
        "endereco",
    ]) {
        return Some(Field::Ip);
    }
    if any(&[
        "tip", "tipi", "tur", "turu", "type", "model", "marka", "no", "typ", "tipo", "modell",
        "modelo", "modele",
    ]) {
        return None;
    }
    let names = [
        "host",
        "hostname",
        "hostadi",
        "cihaz",
        "sunucu",
        "server",
        "device",
        "makine",
        "gerat",
        "geratename",
        "servidor",
        "serveur",
        "dispositivo",
        "equipo",
        "appareil",
        "equipement",
    ];
    if any(&names) || (!sure && any(&["name", "ad", "adi", "isim", "nombre", "nom", "nome"])) {
        return Some(Field::Host);
    }
    None
}

impl ColumnMap {
    fn slot(&mut self, field: Field) -> &mut Option<usize> {
        match field {
            Field::Ip => &mut self.ip,
            Field::Host => &mut self.host,
            Field::Protocol => &mut self.protocol,
            Field::Username => &mut self.username,
            Field::Password => &mut self.password,
        }
    }

    fn guess(row: &Row) -> Self {
        let mut map = Self::default();
        for sure in [true, false] {
            for (column, cell) in row.cells.iter().enumerate() {
                if let Some(field) = field_of(&cell.text, sure) {
                    map.slot(field).get_or_insert(column);
                }
            }
        }
        map
    }

    /// Whether the row this was guessed from is a header.
    fn is_header(&self) -> bool {
        self.password.is_some()
            && (self.ip.is_some() || self.host.is_some() || self.username.is_some())
    }
}

/// `A`, `B`, ... `Z`, `AA`, ...
fn letter(mut column: usize) -> String {
    let mut out = String::new();
    loop {
        out.insert(0, char::from(b'A' + (column % 26) as u8));
        if column < 26 {
            return out;
        }
        column = column / 26 - 1;
    }
}

impl DeviceTable {
    fn new(sheets: Vec<String>, sheet: Option<String>, mut rows: Vec<Row>) -> Self {
        rows.retain(|row| row.cells.iter().any(|cell| !cell.is_empty()));
        // A row with an address is data, whatever words are in it.
        let has_ip = |row: &Row| {
            row.cells
                .iter()
                .any(|c| matches!(Address::parse(&c.text), Some(Address::Ip(_))))
        };
        let header = rows
            .iter()
            .take(HEADER_ROWS)
            .position(|row| !has_ip(row) && ColumnMap::guess(row).is_header());
        Self {
            sheets,
            sheet,
            rows,
            header,
        }
    }

    /// All cells of the rows that are not empty, for tables that are no device
    /// list; `None` where the sheet shows something else than what is stored.
    pub fn cells(&self) -> Vec<Vec<Option<String>>> {
        let cell = |c: &Cell| (!c.unusable).then(|| c.text.trim().to_owned());
        let row = |row: &Row| row.cells.iter().map(cell).collect();
        self.rows.iter().map(row).collect()
    }

    fn data(&self) -> &[Row] {
        &self.rows[self.header.map_or(0, |h| h + 1)..]
    }

    /// Number of rows below the header.
    pub fn len(&self) -> usize {
        self.data().len()
    }

    /// Whether there is nothing below the header.
    pub fn is_empty(&self) -> bool {
        self.data().is_empty()
    }

    /// The columns that have content.
    pub fn columns(&self) -> Vec<(usize, Column)> {
        let width = self.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
        let cell = |row: &Row, c: usize| row.cells.get(c).is_some_and(|cell| !cell.is_empty());
        (0..width)
            .map(|c| {
                let header = self.header.and_then(|h| self.rows.get(h));
                let title = header
                    .and_then(|row| row.cells.get(c))
                    .map(|cell| cell.text.trim().to_owned())
                    .filter(|title| !title.is_empty());
                let column = Column {
                    letter: letter(c),
                    title,
                    filled: self.data().iter().filter(|row| cell(row, c)).count(),
                };
                (c, column)
            })
            .filter(|(_, column)| column.title.is_some() || column.filled > 0)
            .collect()
    }

    /// The mapping suggested by the header.
    pub fn suggested(&self) -> ColumnMap {
        self.header
            .and_then(|h| self.rows.get(h))
            .map(ColumnMap::guess)
            .unwrap_or_default()
    }

    /// Take the logins out of the table.
    pub fn logins(&self, map: &ColumnMap) -> DeviceRows {
        let mut out = DeviceRows::default();
        let nothing = Cell::default();
        for row in self.data() {
            let cell = |column: Option<usize>| {
                let found = column.and_then(|c| row.cells.get(c));
                found.unwrap_or(&nothing)
            };
            let (ip, host) = (cell(map.ip), cell(map.host));
            let (username, password) = (cell(map.username), cell(map.password));
            // Section titles and notes between the devices.
            if [ip, host, username, password].iter().all(|c| c.is_empty()) {
                continue;
            }
            match row_logins(map, ip, host, cell(map.protocol), username, password) {
                Ok(logins) => out.rows.extend(logins.into_iter().map(|login| DeviceRow {
                    line: row.line,
                    login,
                    password: password.text.clone(),
                    number: password.number,
                    spaces: password.text.trim().len() != password.text.len(),
                })),
                Err(reason) => out.skipped.push((row.line, reason)),
            }
        }
        out
    }
}

/// The logins of one row: one for each address and protocol in its cells.
fn row_logins(
    map: &ColumnMap,
    ip: &Cell,
    host: &Cell,
    protocol: &Cell,
    username: &Cell,
    password: &Cell,
) -> Result<Vec<DeviceLogin>, SkipReason> {
    if username.unusable || password.unusable {
        return Err(SkipReason::Unusable);
    }
    if password.is_empty() {
        return Err(SkipReason::NoPassword);
    }
    let protocols: Vec<Option<LoginProtocol>> = if protocol.is_empty() {
        vec![map.all]
    } else {
        let separators = |c: char| c.is_whitespace() || ",;/|+&".contains(c);
        let mut found = Vec::new();
        for word in protocol.text.split(separators).filter(|w| !w.is_empty()) {
            let one = Some(LoginProtocol::parse(word).ok_or(SkipReason::UnknownProtocol)?);
            if !found.contains(&one) {
                found.push(one);
            }
        }
        if found.is_empty() {
            return Err(SkipReason::UnknownProtocol);
        }
        found
    };
    let login = |ip: &str, host: &str, protocol| {
        DeviceLogin::checked(Uuid::new_v4(), ip, host, protocol, &username.text).map_err(|err| {
            match err {
                DeviceLoginError::NoAddress => SkipReason::NoAddress,
                _ => SkipReason::BadAddress,
            }
        })
    };
    let mut out = Vec::new();
    let several = addresses(&ip.text);
    for protocol in protocols {
        if several.len() > 1 {
            // One host name for several addresses would be ambiguous.
            for ip in &several {
                out.push(login(ip, "", protocol)?);
            }
        } else {
            let ip = several.first().map_or(ip.text.as_str(), String::as_str);
            out.push(login(ip, &host.text, protocol)?);
        }
    }
    Ok(out)
}

/// The IP addresses of a cell like `192.0.2.1/24` or `192.0.2.1, 192.0.2.2`;
/// empty when it holds anything else.
fn addresses(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let separators = |c: char| c.is_whitespace() || ",;|".contains(c);
    for part in text.split(separators).filter(|p| !p.is_empty()) {
        let address = match part.split_once('/') {
            Some((address, prefix)) if prefix.parse::<u8>().is_ok_and(|p| p <= 128) => address,
            _ => part,
        };
        match Address::parse(address) {
            Some(ip @ Address::Ip(_)) => out.push(ip.to_string()),
            _ => return Vec::new(),
        }
    }
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(rows: &DeviceRows) -> Vec<String> {
        rows.rows
            .iter()
            .map(|r| {
                format!(
                    "{} {} {} {:?} {}:{}",
                    r.line,
                    r.login.ip.map(|ip| ip.to_string()).unwrap_or_default(),
                    r.login.host.as_deref().unwrap_or("-"),
                    r.login.protocol,
                    r.login.username,
                    r.password.as_str(),
                )
            })
            .collect()
    }

    fn csv(text: &str) -> DeviceTable {
        read_device_table(text.as_bytes(), None).unwrap()
    }

    #[test]
    fn a_turkish_csv_is_mapped_by_its_header() {
        let table = csv(
            "Cihaz listesi;;;;\nSUNUCU ADI;IP ADRESİ;Protokol;KULLANICI ADI;ŞİFRE\n\
             pve1;192.0.2.5;ssh;root;a;b\n\
             pve1;192.0.2.5;https;root@pam;\"x;\"\"y\"\n\
             fw;192.0.2.1;;admin;p\n",
        );
        let map = table.suggested();
        assert_eq!(
            (map.host, map.ip, map.protocol, map.username, map.password),
            (Some(0), Some(1), Some(2), Some(3), Some(4))
        );
        assert_eq!(table.len(), 3);
        assert_eq!(
            text(&table.logins(&map)),
            [
                "3 192.0.2.5 pve1 Some(Ssh) root:a",
                "4 192.0.2.5 pve1 Some(Web) root@pam:x;\"y",
                "5 192.0.2.1 fw None admin:p",
            ]
        );
    }

    #[test]
    fn a_table_without_a_header_shows_no_cell_text() {
        let table = csv("192.0.2.5,root,gizli\n192.0.2.6,root,gizli2\n");
        assert_eq!(table.suggested(), ColumnMap::default());
        let columns = table.columns();
        assert_eq!(columns.len(), 3);
        assert!(columns
            .iter()
            .all(|(_, c)| c.title.is_none() && c.filled == 2));
        assert_eq!(columns[2].1.letter, "C");
        let map = ColumnMap {
            ip: Some(0),
            username: Some(1),
            password: Some(2),
            all: Some(LoginProtocol::Ssh),
            ..ColumnMap::default()
        };
        assert_eq!(
            text(&table.logins(&map))[0],
            "1 192.0.2.5 - Some(Ssh) root:gizli"
        );
        // Data with words of a header in it is still data.
        let table = csv("192.0.2.5,login,password\n");
        assert_eq!((table.suggested(), table.len()), (ColumnMap::default(), 1));
    }

    #[test]
    fn rows_that_cannot_be_used_are_reported_without_their_text() {
        let table = csv("ip,host,protokol,user,password\n\
             ,,ssh,root,a\n\
             192.0.2.300,,ssh,root,a\n\
             192.0.2.1,192.0.2.2,ssh,root,a\n\
             192.0.2.1,,ssh,root,\n\
             192.0.2.1,,konsol,root,a\n\
             \n\
             192.0.2.1/24,,ssh/web,root, a \n\
             \"192.0.2.7, 192.0.2.8\",pve,,root,b\n");
        let found = table.logins(&table.suggested());
        assert_eq!(
            found.skipped,
            [
                (2, SkipReason::NoAddress),
                (3, SkipReason::BadAddress),
                (4, SkipReason::BadAddress),
                (5, SkipReason::NoPassword),
                (6, SkipReason::UnknownProtocol),
            ]
        );
        assert_eq!(
            text(&found),
            [
                "8 192.0.2.1 - Some(Ssh) root: a ",
                "8 192.0.2.1 - Some(Web) root: a ",
                "9 192.0.2.7 - None root:b",
                "9 192.0.2.8 - None root:b",
            ]
        );
        assert!(found.rows[0].spaces && !found.rows[2].spaces);
    }

    #[test]
    fn headers_are_understood() {
        let guess = |titles: &[&str]| {
            let cells = titles.iter().map(|t| Cell::new((*t).into())).collect();
            ColumnMap::guess(&Row { line: 1, cells })
        };
        let map = guess(&[
            "Proje Adı",
            "Cihaz Tipi",
            "Cihaz Adı",
            "Yönetim IP",
            "User Name",
            "Kullanıcı Şifresi",
        ]);
        assert_eq!(
            (map.host, map.ip, map.username, map.password),
            (Some(2), Some(3), Some(4), Some(5))
        );
        let map = guess(&["Name", "Host IP", "Login", "PWD"]);
        assert_eq!((map.host, map.ip), (Some(0), Some(1)));
        // German, Spanish, French, Portuguese.
        for titles in [
            ["Gerätename", "IP-Adresse", "Benutzername", "Kennwort"],
            ["Equipo", "Dirección IP", "Usuario", "Contraseña"],
            [
                "Nom du serveur",
                "Adresse IP",
                "Nom d'utilisateur",
                "Mot de passe",
            ],
            ["Nome do servidor", "Endereço IP", "Usuário", "Senha"],
        ] {
            let map = guess(&titles);
            assert_eq!(
                (map.host, map.ip, map.username, map.password),
                (Some(0), Some(1), Some(2), Some(3)),
                "{titles:?}"
            );
        }
        assert!(!guess(&["Name", "IP"]).is_header());
        assert_eq!(
            [letter(0), letter(25), letter(26), letter(701), letter(702)],
            ["A", "Z", "AA", "ZZ", "AAA"]
        );
    }

    #[test]
    fn a_sheet_far_to_the_right_takes_no_memory() {
        let sheet = |column: u32| {
            let cell = calamine::Cell::new((0, column), Data::String("a".into()));
            let end = calamine::Cell::new((2, column + 1), Data::String("b".into()));
            excel_rows(Range::from_sparse(vec![cell, end]).unwrap(), &[])
        };
        assert!(sheet(16_000).is_empty());
        assert_eq!(sheet(99)[0].cells.len(), 100);
        assert_eq!(sheet(3)[2].cells[4].text.as_str(), "b");
    }

    #[test]
    fn broken_and_foreign_files_are_refused() {
        assert!(matches!(
            read_device_table(b"PK\x03\x04 not a zip", None),
            Err(ImportError::Spreadsheet)
        ));
        assert!(read_device_table(b"", None).unwrap().is_empty());
    }
}

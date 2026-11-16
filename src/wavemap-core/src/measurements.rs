//! Calibration measurements: reading and validating the `x,y,floor,dbm,band` CSV.
//!
//! A bad row is rejected with its line number and reason; the other rows are kept. Problems
//! with the file as a whole (too large, no header, no data, not UTF-8) reject the whole file.
//! Format: `docs/api-notes.md` §2.

use std::path::Path;

use glam::DVec2;
use thiserror::Error;

use crate::geometry::point_segment_distance;
use crate::materials::Band;
use crate::model::{Floor, FloorId, Project};

/// Largest accepted file (bytes).
pub const MAX_BYTES: usize = 10 * 1024 * 1024;
/// Largest accepted number of data rows.
pub const MAX_ROWS: usize = 100_000;
/// Valid power range of a measurement (dBm).
pub const DBM_RANGE: (f64, f64) = (-110.0, 0.0);
/// Tolerance on the floor bounding box (m), so points drawn on the outer walls are accepted.
const BOX_TOLERANCE_M: f64 = 1e-6;

/// Column names, in the order of the documented header.
const COLUMNS: [&str; 5] = ["x", "y", "floor", "dbm", "band"];

/// One accepted measurement.
#[derive(Debug, Clone, PartialEq)]
pub struct Measurement {
    /// Line of the file (1 = header).
    pub line: usize,
    /// Floor the measurement was taken on.
    pub floor: FloorId,
    /// Position on the floor plan (m).
    pub position: DVec2,
    /// Measured power (dBm).
    pub dbm: f64,
    /// Band of the measurement.
    pub band: Band,
}

/// Why a row was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowProblem {
    /// The row does not have one value per column.
    WrongColumns,
    /// A numeric column is empty or not a finite number.
    BadNumber {
        /// Column name.
        column: &'static str,
    },
    /// The band is not one of `2.4`, `2.4GHz`, `5`, `5GHz`.
    BadBand,
    /// No floor with that index or name.
    NoFloor,
    /// The point is outside the floor plan (or the floor has no walls).
    OutsideFloor,
    /// The point lies inside the thickness of a wall.
    InsideWall,
    /// `dbm` outside [`DBM_RANGE`].
    DbmOutOfRange,
}

impl RowProblem {
    /// i18n key of the reason.
    pub fn i18n_key(&self) -> &'static str {
        match self {
            RowProblem::WrongColumns => "calib.row.wrong_columns",
            RowProblem::BadNumber { .. } => "calib.row.bad_number",
            RowProblem::BadBand => "calib.row.bad_band",
            RowProblem::NoFloor => "calib.row.no_floor",
            RowProblem::OutsideFloor => "calib.row.outside_floor",
            RowProblem::InsideWall => "calib.row.inside_wall",
            RowProblem::DbmOutOfRange => "calib.row.dbm_range",
        }
    }
}

/// A rejected row.
#[derive(Debug, Clone, PartialEq)]
pub struct Rejected {
    /// Line of the file (1 = header).
    pub line: usize,
    /// Reason.
    pub problem: RowProblem,
}

/// Outcome of reading a measurement file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeasurementSet {
    /// Valid rows, in file order.
    pub accepted: Vec<Measurement>,
    /// Rejected rows, in file order.
    pub rejected: Vec<Rejected>,
}

impl MeasurementSet {
    /// Number of accepted measurements for `band`.
    pub fn count(&self, band: Band) -> usize {
        self.accepted.iter().filter(|m| m.band == band).count()
    }
}

/// The whole file is not usable.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum MeasurementError {
    /// The file could not be read.
    #[error("cannot read the file: {0}")]
    Io(String),
    /// Larger than [`MAX_BYTES`].
    #[error("file too large ({bytes} bytes, at most {MAX_BYTES})")]
    TooLarge {
        /// File size.
        bytes: usize,
    },
    /// More than [`MAX_ROWS`] data rows.
    #[error("too many rows (more than {MAX_ROWS})")]
    TooManyRows,
    /// Not UTF-8 text.
    #[error("the file is not UTF-8 text")]
    NotUtf8,
    /// The header does not name the columns `x,y,floor,dbm,band`.
    #[error("missing or wrong header: expected x,y,floor,dbm,band")]
    BadHeader,
    /// No data rows.
    #[error("the file has no measurements")]
    Empty,
    /// The CSV structure is broken (e.g. an unterminated quote).
    #[error("malformed CSV: {0}")]
    Malformed(String),
}

impl MeasurementError {
    /// i18n key of the user-facing message.
    pub fn i18n_key(&self) -> &'static str {
        match self {
            MeasurementError::Io(_) => "calib.err.io",
            MeasurementError::TooLarge { .. } => "calib.err.too_large",
            MeasurementError::TooManyRows => "calib.err.too_many_rows",
            MeasurementError::NotUtf8 => "calib.err.not_utf8",
            MeasurementError::BadHeader => "calib.err.header",
            MeasurementError::Empty => "calib.err.empty",
            MeasurementError::Malformed(_) => "calib.err.malformed",
        }
    }
}

/// Reads and validates the measurement file at `path` against `project`.
pub fn read_measurements(
    path: &Path,
    project: &Project,
) -> Result<MeasurementSet, MeasurementError> {
    let size = std::fs::metadata(path)
        .map_err(|e| MeasurementError::Io(e.to_string()))?
        .len();
    let bytes = usize::try_from(size).unwrap_or(usize::MAX);
    if bytes > MAX_BYTES {
        return Err(MeasurementError::TooLarge { bytes });
    }
    let data = std::fs::read(path).map_err(|e| MeasurementError::Io(e.to_string()))?;
    parse_measurements(&data, project)
}

/// 1-based line number of a byte offset, for offsets that only grow. `\r\n`, `\n` and a lone
/// `\r` each end a line.
struct LineCounter<'a> {
    bytes: &'a [u8],
    pos: usize,
    line: usize,
}

impl<'a> LineCounter<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            bytes: text.as_bytes(),
            pos: 0,
            line: 1,
        }
    }

    fn line_at(&mut self, offset: usize) -> usize {
        // With CRLF the reader may report the offset of the `\n` that ends the previous line.
        // A record never starts with a line ending, so skip those first.
        let mut end = offset.min(self.bytes.len());
        while matches!(self.bytes.get(end), Some(b'\r' | b'\n')) {
            end += 1;
        }
        while self.pos < end {
            match self.bytes[self.pos] {
                b'\n' => self.line += 1,
                b'\r' if self.bytes.get(self.pos + 1) != Some(&b'\n') => self.line += 1,
                _ => {}
            }
            self.pos += 1;
        }
        self.line
    }
}

/// Validates the CSV `data` against `project`.
pub fn parse_measurements(
    data: &[u8],
    project: &Project,
) -> Result<MeasurementSet, MeasurementError> {
    if data.len() > MAX_BYTES {
        return Err(MeasurementError::TooLarge { bytes: data.len() });
    }
    let text = std::str::from_utf8(data).map_err(|_| MeasurementError::NotUtf8)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let header = reader
        .headers()
        .map_err(|e| MeasurementError::Malformed(e.to_string()))?
        .clone();
    let cols = column_indices(&header)?;
    let floors = FloorLookup::new(project);
    let mut set = MeasurementSet::default();
    let mut rows = 0usize;
    let mut lines = LineCounter::new(text);
    for record in reader.records() {
        let record = record.map_err(|e| MeasurementError::Malformed(e.to_string()))?;
        // Blank lines are skipped by the reader; a lone empty field is not a row either.
        if record.iter().all(str::is_empty) {
            continue;
        }
        rows += 1;
        if rows > MAX_ROWS {
            return Err(MeasurementError::TooManyRows);
        }
        // The reader's own line count is wrong with CRLF and CR endings: count from the byte.
        let line = record.position().map_or(rows + 1, |p| {
            lines.line_at(usize::try_from(p.byte()).unwrap_or(usize::MAX))
        });
        match parse_row(&record, &cols, header.len(), &floors) {
            Ok((floor, position, dbm, band)) => set.accepted.push(Measurement {
                line,
                floor,
                position,
                dbm,
                band,
            }),
            Err(problem) => set.rejected.push(Rejected { line, problem }),
        }
    }
    if rows == 0 {
        return Err(MeasurementError::Empty);
    }
    Ok(set)
}

/// Position of each column of [`COLUMNS`] in the header (any order, case-insensitive).
fn column_indices(header: &csv::StringRecord) -> Result<[usize; 5], MeasurementError> {
    let mut out = [0usize; 5];
    for (slot, name) in out.iter_mut().zip(COLUMNS) {
        *slot = header
            .iter()
            .position(|h| h.eq_ignore_ascii_case(name))
            .ok_or(MeasurementError::BadHeader)?;
    }
    Ok(out)
}

fn parse_row(
    record: &csv::StringRecord,
    cols: &[usize; 5],
    width: usize,
    floors: &FloorLookup<'_>,
) -> Result<(FloorId, DVec2, f64, Band), RowProblem> {
    let field = |i: usize| record.get(cols[i]).ok_or(RowProblem::WrongColumns);
    if record.len() != width {
        return Err(RowProblem::WrongColumns);
    }
    let x = number(field(0)?, "x")?;
    let y = number(field(1)?, "y")?;
    let dbm = number(field(3)?, "dbm")?;
    let band = parse_band(field(4)?).ok_or(RowProblem::BadBand)?;
    let floor = floors.find(field(2)?).ok_or(RowProblem::NoFloor)?;
    if !(DBM_RANGE.0..=DBM_RANGE.1).contains(&dbm) {
        return Err(RowProblem::DbmOutOfRange);
    }
    let p = DVec2::new(x, y);
    check_position(floor, p)?;
    Ok((floor.id, p, dbm, band))
}

fn number(s: &str, column: &'static str) -> Result<f64, RowProblem> {
    s.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or(RowProblem::BadNumber { column })
}

/// Accepts `2.4`, `2.4GHz`, `2.4 GHz`, `5`, `5GHz` (case-insensitive).
pub fn parse_band(s: &str) -> Option<Band> {
    let lower = s.to_ascii_lowercase();
    let core = lower.strip_suffix("ghz").unwrap_or(&lower).trim_end();
    match core {
        "2.4" => Some(Band::Ghz2_4),
        "5" => Some(Band::Ghz5),
        _ => None,
    }
}

/// The point must be inside the bounding box of the floor walls and outside every wall.
fn check_position(floor: &Floor, p: DVec2) -> Result<(), RowProblem> {
    let (min, max) = floor_bounds(floor).ok_or(RowProblem::OutsideFloor)?;
    let tol = DVec2::splat(BOX_TOLERANCE_M);
    if p.cmplt(min - tol).any() || p.cmpgt(max + tol).any() {
        return Err(RowProblem::OutsideFloor);
    }
    let inside_wall = floor
        .walls
        .iter()
        .any(|w| point_segment_distance(p, w.a, w.b) < w.thickness_cm / 200.0);
    if inside_wall {
        return Err(RowProblem::InsideWall);
    }
    Ok(())
}

/// Bounding box of the wall end points, `None` for a floor without walls.
pub fn floor_bounds(floor: &Floor) -> Option<(DVec2, DVec2)> {
    let mut pts = floor.walls.iter().flat_map(|w| [w.a, w.b]);
    let first = pts.next()?;
    Some(pts.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))))
}

/// Resolves the `floor` column: an index from 0, otherwise a floor name.
struct FloorLookup<'a> {
    floors: &'a [Floor],
}

impl<'a> FloorLookup<'a> {
    fn new(project: &'a Project) -> Self {
        Self {
            floors: &project.floors,
        }
    }

    fn find(&self, s: &str) -> Option<&'a Floor> {
        if let Ok(i) = s.parse::<usize>() {
            if let Some(f) = self.floors.get(i) {
                return Some(f);
            }
        }
        self.floors.iter().find(|f| f.name.trim() == s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{apartment_2br, townhouse_2floor};

    fn parse(text: &str) -> Result<MeasurementSet, MeasurementError> {
        parse_measurements(text.as_bytes(), &townhouse_2floor())
    }

    #[test]
    fn bands_are_parsed_in_every_documented_spelling() {
        for (s, b) in [
            ("2.4", Band::Ghz2_4),
            ("2.4GHz", Band::Ghz2_4),
            ("2.4 ghz", Band::Ghz2_4),
            ("5", Band::Ghz5),
            ("5GHz", Band::Ghz5),
        ] {
            assert_eq!(parse_band(s), Some(b), "{s}");
        }
        assert_eq!(parse_band("6"), None);
        assert_eq!(parse_band(""), None);
    }

    #[test]
    fn header_in_any_order_and_case_is_accepted() {
        let set = parse("BAND,dbm,Floor,y,x\n2.4,-50,0,2.0,2.0\n").unwrap();
        assert_eq!(set.accepted.len(), 1);
        assert_eq!(set.accepted[0].position, DVec2::new(2.0, 2.0));
    }

    #[test]
    fn floor_by_index_or_by_name() {
        let prj = townhouse_2floor();
        let name = prj.floors[1].name.clone();
        let text = format!("x,y,floor,dbm,band\n2,2,1,-50,5\n2,2,{name},-50,5\n");
        let set = parse_measurements(text.as_bytes(), &prj).unwrap();
        assert_eq!(set.accepted.len(), 2);
        assert!(set.accepted.iter().all(|m| m.floor == prj.floors[1].id));
    }

    #[test]
    fn line_numbers_do_not_depend_on_the_line_endings() {
        let prj = apartment_2br();
        for eol in ["\n", "\r\n", "\r"] {
            let text = [
                "x,y,floor,dbm,band",
                "1,1,0,-50,2.4",
                "",
                "1,1,0,-50,7",
                "2,2,0,-60,5",
            ]
            .join(eol);
            let set = parse_measurements(text.as_bytes(), &prj).expect("valid");
            let ok: Vec<usize> = set.accepted.iter().map(|m| m.line).collect();
            let bad: Vec<usize> = set.rejected.iter().map(|r| r.line).collect();
            assert_eq!((ok, bad), (vec![2, 5], vec![4]), "{eol:?}");
        }
    }

    #[test]
    fn row_problems_are_reported_with_their_line() {
        let text = "x,y,floor,dbm,band\n\
                    2,2,0,-50,2.4\n\
                    abc,2,0,-50,2.4\n\
                    2,2,0,-50,7\n\
                    2,2,9,-50,2.4\n\
                    2,2,0,5,2.4\n\
                    2,2,0\n";
        let set = parse(text).unwrap();
        assert_eq!(set.accepted.len(), 1);
        let got: Vec<_> = set
            .rejected
            .iter()
            .map(|r| (r.line, r.problem.clone()))
            .collect();
        assert_eq!(
            got,
            vec![
                (3, RowProblem::BadNumber { column: "x" }),
                (4, RowProblem::BadBand),
                (5, RowProblem::NoFloor),
                (6, RowProblem::DbmOutOfRange),
                (7, RowProblem::WrongColumns),
            ]
        );
    }

    #[test]
    fn whole_file_problems() {
        assert_eq!(parse(""), Err(MeasurementError::BadHeader));
        assert_eq!(
            parse("x,y,floor,dbm\n1,1,0,-50\n"),
            Err(MeasurementError::BadHeader)
        );
        assert_eq!(parse("x,y,floor,dbm,band\n"), Err(MeasurementError::Empty));
        assert_eq!(
            parse("x,y,floor,dbm,band\n\n\n"),
            Err(MeasurementError::Empty)
        );
        let bad = [b'x', b',', 0xff, b'\n'];
        assert_eq!(
            parse_measurements(&bad, &townhouse_2floor()),
            Err(MeasurementError::NotUtf8)
        );
    }

    #[test]
    fn bom_and_crlf_are_accepted() {
        let set = parse("\u{feff}x,y,floor,dbm,band\r\n2,2,0,-50,5GHz\r\n").unwrap();
        assert_eq!(set.accepted.len(), 1);
        assert_eq!(set.accepted[0].band, Band::Ghz5);
    }
}

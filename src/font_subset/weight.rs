//! Static instances for a single TrueType wght axis. Use the same outlines for
//! measurement, native previews, ordinary PDF output and compiled templates.
//! https://learn.microsoft.com/typography/opentype/spec/gvar

use super::*;
use crate::sfnt_outline::{Point, parse_simple_glyph};

#[derive(Debug, Copy, Clone)]
pub(crate) struct Axis {
    pub(crate) min: u16,
    pub(crate) default: u16,
    pub(crate) max: u16,
}

pub(crate) fn axis(source: &[u8]) -> Option<Axis> {
    if !source.starts_with(&TRUE_TYPE_SIGNATURE) || source.len() > 64 * 1024 * 1024 {
        return None;
    }
    let records = table_records(source)?;
    let data = table(&records, *b"fvar")?;
    if read_u32(data, 0)? != 0x10000 || read_u16(data, 8)? != 1 || read_u16(data, 10)? < 20 {
        return None;
    }
    let a = data.get(usize::from(read_u16(data, 4)?)..)?;
    if a.get(..4)? != b"wght" || table(&records, *b"gvar").is_none() {
        return None;
    }
    let whole = |pos| {
        let v = read_u32(a, pos)?;
        (v & 0xffff == 0).then_some((v >> 16) as u16)
    };
    let axis = Axis {
        min: whole(4)?,
        default: whole(8)?,
        max: whole(12)?,
    };
    (axis.min >= 1
        && axis.max <= 1000
        && axis.min < axis.max
        && (axis.min..=axis.max).contains(&axis.default))
    .then_some(axis)
}

fn coordinate(axis: Axis, weight: u16, avar: Option<&[u8]>) -> Option<f64> {
    let distance = if weight < axis.default {
        axis.default - axis.min
    } else {
        axis.max - axis.default
    };
    if distance == 0 || !(axis.min..=axis.max).contains(&weight) {
        return None;
    }
    let x = (f64::from(weight) - f64::from(axis.default)) * 16384.0 / f64::from(distance);
    let Some(data) = avar else {
        return Some(x.round());
    };
    if read_u32(data, 0)? != 0x10000 || read_u16(data, 6)? != 1 {
        return None;
    }
    let mut last = None;
    let mut mapped = None;
    for i in 0..usize::from(read_u16(data, 8)?) {
        let from = f64::from(read_i16(data, 10 + i * 4)?);
        let to = f64::from(read_i16(data, 12 + i * 4)?);
        if from.abs() > 16384.0 || to.abs() > 16384.0 {
            return None;
        }
        if let Some((prev, dest)) = last {
            if from <= prev || to < dest {
                return None;
            }
            if prev <= x && x <= from {
                mapped = Some((dest + (x - prev) * (to - dest) / (from - prev) + 0.5_f64).floor());
            }
        }
        last = Some((from, to));
    }
    mapped
}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (part, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(part)
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn word(&mut self) -> Option<u16> {
        read_u16(self.take(2)?, 0)
    }
    fn scalar(&mut self) -> Option<f64> {
        let v = f64::from(self.word()? as i16);
        (v.abs() <= 16384.0).then_some(v)
    }
    // A zero count means all points, including the four phantom points.
    fn points(&mut self, limit: usize) -> Option<Vec<usize>> {
        let mut n = usize::from(self.byte()?);
        if n & 128 != 0 {
            n = ((n & 127) << 8) | usize::from(self.byte()?);
        }
        if n > limit {
            return None;
        }
        let mut ids = Vec::with_capacity(n);
        let mut at = 0;
        while ids.len() < n {
            let header = self.byte()?;
            let len = usize::from(header & 127) + 1;
            if len > n - ids.len() {
                return None;
            }
            for _ in 0..len {
                let step = if header & 128 != 0 {
                    usize::from(self.word()?)
                } else {
                    usize::from(self.byte()?)
                };
                at += step;
                if at >= limit || (step == 0 && !ids.is_empty()) {
                    return None;
                }
                ids.push(at);
            }
        }
        Some(ids)
    }
    fn deltas(&mut self, n: usize) -> Option<Vec<f64>> {
        let mut values = Vec::with_capacity(n);
        while values.len() < n {
            let run = self.byte()?;
            let len = usize::from(run & 63) + 1;
            if len > n - values.len() {
                return None;
            }
            for _ in 0..len {
                values.push(if run & 128 != 0 {
                    0.0
                } else if run & 64 != 0 {
                    f64::from(self.word()? as i16)
                } else {
                    f64::from(self.byte()? as i8)
                });
            }
        }
        Some(values)
    }
}

// Interpolate untouched points independently for x and y around each closed
// contour. Phantom points never take part in contour interpolation.
fn interpolate(coords: &[[f64; 2]], shifts: &mut [Option<[f64; 2]>]) {
    let Some(first) = shifts.iter().position(Option::is_some) else {
        return;
    };
    let mut left = first;
    let mut dl = shifts[first].unwrap_or_default();
    for i in first + 1..=first + shifts.len() {
        let right = i % shifts.len();
        let Some(dr) = shifts[right] else { continue };
        for pos in left + 1..i {
            let j = pos % shifts.len();
            let mut delta = [0.0; 2];
            for axis in 0..2 {
                let x = coords[j][axis];
                let x0 = coords[left % coords.len()][axis];
                let x1 = coords[right][axis];
                delta[axis] = if x0 == x1 {
                    if dl[axis] == dr[axis] { dl[axis] } else { 0.0 }
                } else {
                    let f = ((x - x0) / (x1 - x0)).clamp(0.0, 1.0);
                    dl[axis] + (dr[axis] - dl[axis]) * f
                };
            }
            shifts[j] = Some(delta);
        }
        left = i;
        dl = dr;
    }
}

fn apply_deltas(
    data: &[u8],
    tuples: &[u8],
    coords: &[[f64; 2]],
    contours: &[Vec<Point>],
    x: f64,
    budget: &mut usize,
) -> Option<Vec<[f64; 2]>> {
    let mut result = coords.to_vec();
    if data.is_empty() {
        return Some(result);
    }
    let flags = read_u16(data, 0)?;
    let n = usize::from(flags & 0xfff);
    *budget = budget.checked_sub(n.checked_mul(coords.len())?)?;
    let offset = usize::from(read_u16(data, 2)?);
    let mut headers = Cursor(data.get(4..offset)?);
    let mut payload = Cursor(data.get(offset..)?);
    let shared = if flags & 0x8000 != 0 {
        payload.points(coords.len())?
    } else {
        Vec::new()
    };
    for _ in 0..n {
        let size = headers.word()?;
        let index = headers.word()?;
        let mut bytes = Cursor(payload.take(usize::from(size))?);
        let peak = if index & 0x8000 != 0 {
            headers.scalar()?
        } else {
            Cursor(tuples.get(usize::from(index & 0xfff) * 2..)?).scalar()?
        };
        let (start, end) = if index & 0x4000 != 0 {
            (headers.scalar()?, headers.scalar()?)
        } else {
            (peak.min(0.0), peak.max(0.0))
        };
        if start > peak || peak > end || (start < 0.0 && end > 0.0 && peak != 0.0) {
            return None;
        }
        let factor = if peak == 0.0 || x == peak {
            1.0
        } else if x <= start || x >= end {
            continue;
        } else if x < peak {
            (x - start) / (peak - start)
        } else {
            (end - x) / (end - peak)
        };
        let private;
        let ids = if index & 0x2000 != 0 {
            private = bytes.points(coords.len())?;
            &private
        } else {
            &shared
        };
        let count = if ids.is_empty() {
            coords.len()
        } else {
            ids.len()
        };
        let dx = bytes.deltas(count)?;
        let dy = bytes.deltas(count)?;
        let mut shifts = vec![None; coords.len()];
        for j in 0..count {
            shifts[ids.get(j).copied().unwrap_or(j)] = Some([dx[j], dy[j]]);
        }
        if !ids.is_empty() {
            let mut offset = 0;
            for contour in contours {
                let end = offset + contour.len();
                interpolate(coords.get(offset..end)?, shifts.get_mut(offset..end)?);
                offset = end;
            }
        }
        for (point, shift) in result.iter_mut().zip(shifts) {
            if let Some([dx, dy]) = shift {
                point[0] += factor * dx;
                point[1] += factor * dy;
            }
        }
    }
    Some(result)
}

fn rounded(x: f64) -> Option<i16> {
    let v = (x + 0.5).floor();
    (v >= f64::from(i16::MIN) && v <= f64::from(i16::MAX)).then_some(v as i16)
}

fn write_outline(
    glyf: &mut Vec<u8>,
    contours: &[Vec<Point>],
    points: &[[f64; 2]],
) -> Option<[i16; 4]> {
    let mut bounds = [i16::MAX, i16::MAX, i16::MIN, i16::MIN];
    let mut flags = Vec::with_capacity(points.len());
    let mut streams = [Vec::new(), Vec::new()];
    let mut prev = [0i16; 2];
    for (i, (original, xy)) in contours.iter().flatten().zip(points).enumerate() {
        let mut flag = u8::from(original.on_curve);
        // Variable outline instances may contain overlapping contours.
        if i == 0 {
            flag |= 0x40;
        }
        for axis in 0..2 {
            let current = rounded(xy[axis])?;
            bounds[axis] = bounds[axis].min(current);
            bounds[axis + 2] = bounds[axis + 2].max(current);
            let step = current.checked_sub(prev[axis])?;
            prev[axis] = current;
            if step == 0 {
                flag |= 0x10 << axis;
            } else if step.unsigned_abs() <= 255 {
                flag |= 2 << axis;
                if step > 0 {
                    flag |= 0x10 << axis;
                }
                streams[axis].push(step.unsigned_abs() as u8);
            } else {
                streams[axis].extend_from_slice(&step.to_be_bytes());
            }
        }
        flags.push(flag);
    }
    if flags.len() != points.len() || flags.is_empty() {
        return None;
    }
    glyf.extend_from_slice(&i16::try_from(contours.len()).ok()?.to_be_bytes());
    for v in bounds {
        glyf.extend_from_slice(&v.to_be_bytes());
    }
    let mut end = 0;
    for contour in contours {
        end += contour.len();
        glyf.extend_from_slice(&u16::try_from(end.checked_sub(1)?).ok()?.to_be_bytes());
    }
    glyf.extend_from_slice(&[0, 0]); // No hints from another instance.
    glyf.extend_from_slice(&flags);
    for stream in streams {
        glyf.extend_from_slice(&stream);
    }
    if glyf.len() % 2 != 0 {
        glyf.push(0);
    }
    Some(bounds)
}

fn static_names(data: &[u8], name: &str, weight: u16) -> Option<Vec<u8>> {
    let mut result = data.to_vec();
    let start = usize::from(read_u16(data, 4)?);
    let count = usize::from(read_u16(data, 2)?);
    if start < 6 + count * 12 || start > data.len() {
        return None;
    }
    let style = format!("Weight {weight}");
    for i in 0..count {
        let at = 6 + i * 12;
        let value = match read_u16(data, at + 6)? {
            1 | 3 | 4 | 6 => name,
            2 | 17 => &style,
            _ => continue,
        };
        let encoded = match read_u16(data, at)? {
            0 | 3 => value
                .encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect::<Vec<_>>(),
            1 if value.is_ascii() => value.as_bytes().to_vec(),
            _ => continue,
        };
        let offset = u16::try_from(result.len() - start).ok()?;
        write_u16(&mut result, at + 8, u16::try_from(encoded.len()).ok()?)?;
        write_u16(&mut result, at + 10, offset)?;
        result.extend_from_slice(&encoded);
    }
    Some(result)
}

pub(crate) fn instantiate(source: &[u8], weight: u16, name: &str) -> Option<Vec<u8>> {
    let axis = axis(source)?;
    let mut records = table_records(source)?;
    let x = coordinate(axis, weight, table(&records, *b"avar"))?;
    let mut head = table(&records, *b"head")?.to_vec();
    let mut hhea = table(&records, *b"hhea")?.to_vec();
    let old_metrics = table(&records, *b"hmtx")?;
    let long_count = usize::from(read_u16(&hhea, 34)?);
    let old_glyf = table(&records, *b"glyf")?;
    let count = read_u16(table(&records, *b"maxp")?, 4)?;
    let total = usize::from(count);
    if long_count == 0 || long_count > total {
        return None;
    }
    let old_offsets = read_loca(
        table(&records, *b"loca")?,
        total,
        match read_i16(&head, 50)? {
            0 => false,
            1 => true,
            _ => return None,
        },
        old_glyf.len(),
    )?;
    let gvar = table(&records, *b"gvar")?;
    if read_u32(gvar, 0)? != 0x10000 || read_u16(gvar, 4)? != 1 || read_u16(gvar, 12)? != count {
        return None;
    }
    let shared = usize::try_from(read_u32(gvar, 8)?).ok()?;
    let tuples = gvar
        .get(shared..)?
        .get(..usize::from(read_u16(gvar, 6)?) * 2)?;
    let variations = gvar.get(usize::try_from(read_u32(gvar, 16)?).ok()?..)?;
    let ranges = read_loca(
        gvar.get(20..)?,
        total,
        read_u16(gvar, 14)? & 1 != 0,
        variations.len(),
    )?;
    let mut glyf = Vec::new();
    let mut offsets = vec![0];
    let mut metrics = Vec::with_capacity(total * 4);
    let mut bounds = [i16::MAX, i16::MAX, i16::MIN, i16::MIN];
    // Bound both decompressed output and work across all tuples, even for
    // highly compressed repeat flags and private point lists.
    let mut budget = 16_000_000usize;
    for i in 0..total {
        let raw = old_glyf.get(old_offsets[i]..old_offsets[i + 1])?;
        let blob = variations.get(ranges[i]..ranges[i + 1])?;
        let advance = read_u16(old_metrics, i.min(long_count - 1) * 4)?;
        let bearing = read_i16(
            old_metrics,
            if i < long_count {
                i * 4 + 2
            } else {
                4 * long_count + (i - long_count) * 2
            },
        )?;
        let n = if raw.is_empty() {
            0
        } else {
            usize::try_from(read_i16(raw, 0)?).ok()?
        };
        let contours = parse_simple_glyph(raw, n)?;
        if contours.len() != n {
            return None;
        }
        let mut coords: Vec<_> = contours
            .iter()
            .flatten()
            .map(|p| [f64::from(p.x), f64::from(p.y)])
            .collect();
        let end = coords.len();
        budget = budget.checked_sub(end)?;
        // TrueType gvar includes the same horizontal advances as HVAR in
        // the first two phantom points. Applying both would double the delta.
        let left = if n == 0 {
            0.0
        } else {
            f64::from(read_i16(raw, 2)?) - f64::from(bearing)
        };
        coords.extend([
            [left, 0.0],
            [left + f64::from(advance), 0.0],
            [0.0; 2],
            [0.0; 2],
        ]);
        let output = apply_deltas(blob, tuples, &coords, &contours, x, &mut budget)?;
        let width = (output[end + 1][0] - output[end][0] + 0.5).floor();
        if !(0.0..=65535.0).contains(&width) {
            return None;
        }
        let lsb = if n == 0 {
            bearing
        } else {
            let b = write_outline(&mut glyf, &contours, &output[..end])?;
            for k in 0..2 {
                bounds[k] = bounds[k].min(b[k]);
                bounds[k + 2] = bounds[k + 2].max(b[k + 2]);
            }
            rounded(f64::from(b[0]) - output[end][0])?
        };
        if glyf.len() > 64 * 1024 * 1024 {
            return None;
        }
        metrics.extend_from_slice(&(width as u16).to_be_bytes());
        metrics.extend_from_slice(&lsb.to_be_bytes());
        offsets.push(glyf.len());
    }
    if glyf.is_empty() {
        return None;
    }
    let loca = offsets
        .iter()
        .flat_map(|v| (*v as u32).to_be_bytes())
        .collect::<Vec<_>>();
    write_u32(&mut head, 8, 0)?;
    write_u16(&mut head, 50, 1)?;
    for (k, value) in bounds.iter().enumerate() {
        write_u16(&mut head, 36 + k * 2, *value as u16)?;
    }
    let style = read_u16(&head, 44)? & !1;
    write_u16(&mut head, 44, style | u16::from(weight >= 700))?;
    write_u16(&mut hhea, 34, count)?;
    records.iter_mut().find(|r| &r.tag == b"hhea")?.data = &hhea;
    let header =
        subset_horizontal_header(&records, &glyf, &offsets, &metrics, &(0..count).collect())?;
    let mut os2 = table(&records, *b"OS/2")?.to_vec();
    write_u16(&mut os2, 4, weight)?;
    let mut flags = read_u16(&os2, 62)? & !0x60;
    if weight >= 700 {
        flags |= 0x20;
    } else if weight == 400 && flags & 1 == 0 {
        flags |= 0x40;
    }
    write_u16(&mut os2, 62, flags)?;
    let mut tables = vec![
        (*b"head", head),
        (*b"hhea", header),
        (*b"hmtx", metrics),
        (*b"OS/2", os2),
        (*b"glyf", glyf),
        (*b"loca", loca),
        (
            *b"name",
            static_names(table(&records, *b"name")?, name, weight)?,
        ),
    ];
    // Preserve glyph IDs and layout tables. Never apply variation data a
    // second time when the ordinary subsetter embeds this static face.
    for tag in [
        *b"maxp", *b"cmap", *b"post", *b"gasp", *b"GDEF", *b"GPOS", *b"GSUB", *b"kern",
    ] {
        if let Some(data) = table(&records, tag) {
            tables.push((tag, data.to_vec()));
        }
    }
    assemble_sfnt(TRUE_TYPE_SIGNATURE, tables)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weight_region_normalizes_on_both_sides_of_default() {
        let axis = Axis {
            min: 100,
            default: 400,
            max: 900,
        };
        assert_eq!(coordinate(axis, 250, None), Some(-8192.0));
        assert_eq!(coordinate(axis, 650, None), Some(8192.0));
        assert!(coordinate(axis, 950, None).is_none());
        assert!(coordinate(axis, 600, Some(&[0; 12])).is_none());
    }

    #[test]
    fn sparse_contours_wrap_and_do_not_leak_between_axes() {
        let coords = [[0.0, 1.0], [1.0, 0.0], [2.0, 1.0], [1.0, 2.0]];
        let mut shifts = [None, Some([2.0, 1.0]), None, Some([2.0, 5.0])];
        interpolate(&coords, &mut shifts);
        assert_eq!(shifts[0], Some([2.0, 3.0]));
        assert_eq!(shifts[2], Some([2.0, 3.0]));
        let mut one = [None, Some([1.0, 2.0]), None, None];
        interpolate(&coords, &mut one);
        assert_eq!(one, [Some([1.0, 2.0]); 4]);
    }

    #[test]
    fn bad_runs_and_oversized_glyph_work_are_rejected() {
        assert!(Cursor(&[2, 1, 1, 0]).points(8).is_none());
        assert!(Cursor(&[1, 0, 8]).points(8).is_none());
        assert!(Cursor(&[1, 128, 0]).points(8).is_none());
        assert!(Cursor(&[0x83]).deltas(3).is_none());
        assert!(Cursor(&[0x40, 0]).deltas(1).is_none());
        assert_eq!(
            Cursor(&[0x80, 0, 255, 0x40, 1, 0]).deltas(3),
            Some(vec![0.0, -1.0, 256.0])
        );
        let mut budget = 3;
        assert!(
            apply_deltas(&[0, 1, 0, 4], &[], &[[0.0; 2]; 4], &[], 8192.0, &mut budget).is_none()
        );
    }
}

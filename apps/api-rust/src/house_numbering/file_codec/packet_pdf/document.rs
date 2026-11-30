use super::{finish, invalid_record, Content, PacketPage, Typesetter, HEIGHT, PT};
use crate::cartography::renderer::Canvas;
use ovg_core::AppError;
use pdf_writer::Name;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

mod docx;
pub(super) const WIDTH: u32 = 1200;
pub(super) const MAP_HEIGHT: u32 = 700;
const INK: [u8; 3] = [20, 28, 36];
const MAP_NAMES: [&str; 3] = [
    "Sơ đồ 1 - Vị trí tổng thể",
    "Sơ đồ 2 - Tuyến và vị trí nhà",
    "Sơ đồ 3 - Đối chiếu số nhà lân cận",
];

type Point = (f64, f64);
fn points(geometry: &Value) -> Vec<Point> {
    fn xy(v: &Value) -> Option<Point> {
        Some((v.get(0)?.as_f64()?, v.get(1)?.as_f64()?))
    }
    let coords = &geometry["coordinates"];
    match geometry["type"].as_str() {
        Some("Point") => xy(coords).into_iter().collect(),
        Some("LineString") => coords
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(xy)
            .collect(),
        Some("Polygon") => coords
            .get(0)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(xy)
            .collect(),
        _ => Vec::new(),
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    min: Point,
    max: Point,
}
impl Bounds {
    fn new() -> Self {
        Self {
            min: (f64::INFINITY, f64::INFINITY),
            max: (f64::NEG_INFINITY, f64::NEG_INFINITY),
        }
    }
    fn add(&mut self, (x, y): Point) {
        self.min.0 = self.min.0.min(x);
        self.min.1 = self.min.1.min(y);
        self.max.0 = self.max.0.max(x);
        self.max.1 = self.max.1.max(y);
    }
    fn project(&self, (x, y): Point) -> Point {
        let scale = (1060. / (self.max.0 - self.min.0).max(1.))
            .min(505. / (self.max.1 - self.min.1).max(1.));
        (
            70. + (x - self.min.0) * scale,
            630. - (y - self.min.1) * scale,
        )
    }
}

struct Diagrams<'a> {
    snapshot: &'a Value,
    extent: Bounds,
    route: Vec<Point>,
    subject: Vec<Point>,
    neighbors: Vec<(Point, &'a str)>,
}

impl<'a> Diagrams<'a> {
    fn new(snapshot: &'a Value) -> Result<Self, AppError> {
        let route = points(&snapshot["route_geometry"]);
        let subject = points(&snapshot["building_geometry"]);
        let buildings = snapshot["route_buildings"]
            .as_array()
            .ok_or_else(invalid_record)?;
        let mut extent = Bounds::new();
        for &p in route.iter().chain(&subject) {
            extent.add(p);
        }
        let mut neighbors = Vec::new();
        for b in buildings {
            let geometry = points(&b["geometry"]);
            if let Some(&p) = geometry.first() {
                neighbors.push((p, b["number_text"].as_str().unwrap_or("")));
            }
            for p in geometry {
                extent.add(p);
            }
        }
        Ok(Self {
            snapshot,
            route,
            subject,
            neighbors,
            extent,
        })
    }

    fn render(&self, index: usize) -> Canvas {
        let mut bounds = self.extent;
        if let (1, Some(&(x, y))) = (index, self.subject.first()) {
            let r = self.snapshot["detail_radius"]
                .as_f64()
                .unwrap_or(40.)
                .max(10.);
            bounds = Bounds {
                min: (x - r, y - r),
                max: (x + r, y + r),
            };
            for &p in &self.subject {
                bounds.add(p);
            }
        }
        let mut image = Canvas::new(WIDTH, MAP_HEIGHT, [255; 3]);
        let clip = Some([0, 109, WIDTH as i32 - 1, MAP_HEIGHT as i32 - 1]);
        for pair in self.route.windows(2) {
            let (x, y) = bounds.project(pair[0]);
            let (u, v) = bounds.project(pair[1]);
            image.draw_line(x, y, u, v, INK, 5, clip);
        }
        for &(p, number) in &self.neighbors {
            let (x, y) = bounds.project(p);
            if !(-16. ..=1216.).contains(&x) || !(90. ..=716.).contains(&y) {
                continue;
            }
            image.stroke_circle(x, y, 7, INK, 2, clip);
            if index != 0 && !number.is_empty() {
                image.draw_text_at_size(x as i32 + 10, y as i32 - 22, number, INK, 22., clip);
            }
        }
        if let Some(&p) = self.subject.first() {
            let (x, y) = bounds.project(p);
            image.stroke_circle(x, y, 13, INK, 5, clip);
            image.draw_text_at_size(
                (x as i32 + 18).min(1040),
                y as i32 + 8,
                "Vị trí hồ sơ",
                INK,
                22.,
                clip,
            );
        } else {
            image.draw_text_at_size(
                30,
                112,
                "Chưa có tọa độ công trình trong hồ sơ.",
                INK,
                22.,
                clip,
            );
        }
        let crs = self.snapshot["crs_code"]
            .as_i64()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "—".into());
        let route = self.snapshot["route_name"].as_str().unwrap_or("—");
        image.draw_text_at_size(30, 10, MAP_NAMES[index], INK, 32., None);
        image.draw_text_at_size(
            30,
            60,
            &format!("CRS: EPSG:{crs} | Tuyến: {route}"),
            INK,
            22.,
            None,
        );
        image
    }
}

fn plaque(request: &Value, limit: usize) -> Result<Vec<u8>, AppError> {
    let mut font = Typesetter::new();
    let mut p = PacketPage::from(Content::new());
    p.size = (1400., 900.);
    p.content
        .set_line_width(10. * PT)
        .rect(35. * PT, 35. * PT, 1330. * PT, 830. * PT)
        .stroke();
    for (key, top, nominal) in [("number_text", 195., 260_f32), ("route_name", 570., 58.)] {
        let text = request["snapshot"][key].as_str().unwrap_or("");
        let units: f32 = text.nfc().map(|c| font.metrics(c).1).sum();
        let size = nominal.min(1250. / units.max(1.));
        let x = (1400. - size * units) / 2.;
        font.put(
            &mut p.content,
            text,
            (x, HEIGHT - 900. + top),
            1252.,
            size,
            true,
        )?;
    }
    finish(font, vec![p], limit)
}

pub(in crate::house_numbering::file_codec) fn encode(
    request: &Value,
    limit: usize,
) -> Result<Vec<u8>, AppError> {
    match request["doc_type"].as_str() {
        Some("plate") if request["format"] == "pdf" => return plaque(request, limit),
        Some("inspection" | "house_form" | "certificate") => {}
        _ => return Err(invalid_record()),
    }
    let title = request["title"].as_str().ok_or_else(invalid_record)?;
    let lines = request["lines"]
        .as_array()
        .ok_or_else(invalid_record)?
        .iter()
        .map(|line| line.as_str().ok_or_else(invalid_record))
        .collect::<Result<Vec<_>, _>>()?;
    let maps = Diagrams::new(&request["snapshot"])?;
    if request["format"] == "docx" {
        return docx::encode(title, &lines, &maps, limit);
    }
    if request["format"] != "pdf" {
        return Err(invalid_record());
    }
    let mut font = Typesetter::new();
    let mut page = Content::new();
    font.put(&mut page, title, (70., 70.), 1100., 36., true)?;
    let mut pages = Vec::new();
    let mut y = 150.;
    for line in lines {
        let mut part = String::new();
        let mut width = 0.;
        let mut count = 0;
        for c in line.nfc().chain(std::iter::once('\n')) {
            let advance = font.metrics(c).1 * 24.;
            if c == '\n' || width + advance > 1098. || count >= 510 {
                if y > 1640. {
                    pages.push(std::mem::replace(&mut page, Content::new()).into());
                    y = 70.;
                }
                font.put(&mut page, &part, (70., y), 1100., 24., false)?;
                y += 38.;
                part.clear();
                width = 0.;
                count = 0;
            }
            if c != '\n' {
                part.push(c);
                width += advance;
                count += 1;
            }
        }
    }
    pages.push(page.into());
    for i in 0..MAP_NAMES.len() {
        let image = maps.render(i);
        let mut map = PacketPage::from(Content::new());
        let w = 1100. * PT;
        let h = w * MAP_HEIGHT as f32 / WIDTH as f32;
        map.content
            .save_state()
            .transform([w, 0., 0., h, 70. * PT, (HEIGHT * PT - h) / 2.])
            .x_object(Name(b"Diagram"))
            .restore_state();
        map.diagram = Some(miniz_oxide::deflate::compress_to_vec_zlib(&image.rgb, 6));
        pages.push(map);
    }
    finish(font, pages, limit)
}

use super::{Diagrams, MAP_HEIGHT, MAP_NAMES, WIDTH};
use crate::cartography::renderer::encode_png;
use crate::house_numbering::file_codec::export::{io_error, zip_error, Output};
use ovg_core::AppError;
use std::fmt::Write as _;
use std::io::Write;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
 xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
 xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
 xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
 xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>"#;
const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
const ROOT_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

fn paragraph(body: &mut String, text: &str, title: bool) {
    body.push_str("<w:p><w:r>");
    if title {
        body.push_str(r#"<w:rPr><w:b/><w:sz w:val="36"/></w:rPr>"#);
    }
    body.push_str(r#"<w:t xml:space="preserve">"#);
    for c in text.chars() {
        match c {
            '&' => body.push_str("&amp;"),
            '<' => body.push_str("&lt;"),
            '>' => body.push_str("&gt;"),
            '\t' | '\n' | '\r' => body.push(c),
            c if c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}' => body.push(c),
            _ => body.push('\u{fffd}'),
        }
    }
    body.push_str("</w:t></w:r></w:p>");
}

pub(super) fn encode(
    title: &str,
    lines: &[&str],
    maps: &Diagrams<'_>,
    limit: usize,
) -> Result<Vec<u8>, AppError> {
    let mut body = String::from(HEADER);
    paragraph(&mut body, title, true);
    for line in lines {
        paragraph(&mut body, line, false);
    }
    let mut rels = String::from(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    let mut zip = ZipWriter::new_stream(Output::new(limit));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (index, caption) in MAP_NAMES.iter().enumerate() {
        let id = index + 1;
        let filename = format!("media/map{id}.png");
        write!(rels,r#"<Relationship Id="rId{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{filename}"/>"#).unwrap();
        write!(body,r#"<w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0">
<wp:extent cx="6300000" cy="3675000"/><wp:docPr id="{id}" name="Map {id}" descr="{caption}"/>
<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic>
<pic:nvPicPr><pic:cNvPr id="{id}" name="map{id}.png"/><pic:cNvPicPr/></pic:nvPicPr>
<pic:blipFill><a:blip r:embed="rId{id}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="6300000" cy="3675000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>
</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#).unwrap();
        let image = maps.render(index);
        zip.start_file(format!("word/{filename}"), opts)
            .map_err(zip_error)?;
        zip.write_all(&encode_png(WIDTH, MAP_HEIGHT, 150, &image.rgb))
            .map_err(io_error)?;
    }
    rels.push_str("</Relationships>");
    body.push_str(r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="900" w:right="900" w:bottom="900" w:left="900"/></w:sectPr></w:body></w:document>"#);
    for (name, data) in [
        ("[Content_Types].xml", TYPES),
        ("_rels/.rels", ROOT_RELS),
        ("word/document.xml", &body),
        ("word/_rels/document.xml.rels", &rels),
    ] {
        zip.start_file(name, opts).map_err(zip_error)?;
        zip.write_all(data.as_bytes()).map_err(io_error)?;
    }
    Ok(zip.finish().map_err(zip_error)?.into_inner().bytes)
}

//! Bounded capabilities XML with ElementTree-equivalent accessors.
use super::{unavailable, Fail, XML_MAX};
use roxmltree::{Document, Node};

pub(super) type El<'a, 'i> = Node<'a, 'i>;

/// `_xml`: UTF-8 (optional BOM), no DTD/CDATA/comment/NUL, <=32 deep,
/// <=5000 elements and <=40 attributes per element.
pub(super) fn parse(raw: &[u8]) -> Result<Document<'_>, Fail> {
    if raw.len() > XML_MAX {
        return Err(unavailable());
    }
    let raw = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
    let text = std::str::from_utf8(raw).map_err(|_| unavailable())?;
    if text.contains("<!") || text.contains('\0') {
        return Err(unavailable());
    }
    let doc = Document::parse(text).map_err(|_| unavailable())?;
    let mut count = 0;
    let mut stack = vec![(doc.root_element(), 0)];
    while let Some((element, depth)) = stack.pop() {
        count += 1;
        if depth > 32 || count > 5000 || element.attributes().len() > 40 {
            return Err(unavailable());
        }
        stack.extend(children_all(element).map(|c| (c, depth + 1)));
    }
    Ok(doc)
}

fn children_all<'a, 'i>(parent: El<'a, 'i>) -> impl Iterator<Item = El<'a, 'i>> {
    parent.children().filter(Node::is_element)
}

/// `_tag`: local name, namespace ignored.
pub(super) fn tag<'a>(element: El<'a, '_>) -> &'a str {
    element.tag_name().name()
}

pub(super) fn children<'a, 'i>(parent: El<'a, 'i>, name: &str) -> Vec<El<'a, 'i>> {
    children_all(parent).filter(|c| tag(*c) == name).collect()
}

pub(super) fn child<'a, 'i>(parent: El<'a, 'i>, name: &str) -> Result<El<'a, 'i>, Fail> {
    match children(parent, name)[..] {
        [one] => Ok(one),
        _ => Err(unavailable()),
    }
}

/// ElementTree `.text`: character data before the first child element
/// (processing instructions are not tree nodes there). `None` when empty.
pub(super) fn text(element: El) -> Option<String> {
    let mut out = String::new();
    for node in element.children() {
        if node.is_element() {
            break;
        }
        if node.is_text() {
            out.push_str(node.text().unwrap_or_default());
        }
    }
    (!out.is_empty()).then_some(out)
}

/// `(_child(parent, name).text or "").strip()`
pub(super) fn value(parent: El, name: &str) -> Result<String, Fail> {
    Ok(super::py_strip(&text(child(parent, name)?).unwrap_or_default()).to_owned())
}

/// Unprefixed attribute, as `element.get(name)`.
pub(super) fn attr<'a>(element: El<'a, '_>, name: &str) -> Option<&'a str> {
    element.attribute(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_or_oversized_xml() {
        for bad in [
            "<!DOCTYPE a [<!ENTITY x 'y'>]><a>&x;</a>".to_owned(),
            "<a><![CDATA[x]]></a>".to_owned(),
            "<a><!-- c --></a>".to_owned(),
            "<a>\0</a>".to_owned(),
            "<a>&unknown;</a>".to_owned(),
            "<a><b></a>".to_owned(),
            "<p:a/>".to_owned(),
            format!("{}{}", "<a>".repeat(34), "</a>".repeat(34)),
            format!("<a>{}</a>", "<b/>".repeat(5000)),
            format!(
                "<a {}/>",
                (0..41)
                    .map(|i| format!("a{i}='1'"))
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
            format!("<a>{}</a>", " ".repeat(XML_MAX)),
        ] {
            assert!(
                parse(bad.as_bytes()).is_err(),
                "{}",
                &bad[..bad.len().min(40)]
            );
        }
        assert!(parse(b"\xef\xbb\xbf<a/>").is_ok());
        assert!(parse(b"<a>\xff</a>").is_err());
        let ok = format!("{}{}", "<a>".repeat(33), "</a>".repeat(33));
        assert!(parse(ok.as_bytes()).is_ok());
        // xmlns declarations are not ElementTree attributes.
        let ns = format!(
            "<a {}/>",
            (0..41)
                .map(|i| format!("xmlns:n{i}='u{i}'"))
                .collect::<Vec<_>>()
                .join(" ")
        );
        assert!(parse(ns.as_bytes()).is_ok());
    }

    #[test]
    fn element_tree_text_semantics() {
        let doc = parse(b"<a><n> x<?pi?>y </n><m>a<b/>c</m><e/></a>").unwrap();
        let root = doc.root_element();
        assert_eq!(value(root, "n").unwrap(), "xy");
        assert_eq!(text(child(root, "m").unwrap()).as_deref(), Some("a"));
        assert_eq!(text(child(root, "e").unwrap()), None);
        assert!(child(root, "missing").is_err());
    }
}

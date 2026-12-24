use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    Document,
    Element {
        tag: String,
        attrs: HashMap<String, String>,
    },
    Text(String),
}

#[derive(Debug, Clone)]
pub struct DomNode {
    pub id: NodeId,
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
}

#[derive(Debug, Clone)]
pub struct DomTree {
    nodes: Vec<DomNode>,
    document: NodeId,
}

impl Default for DomTree {
    fn default() -> Self {
        Self::new()
    }
}

impl DomTree {
    pub fn new() -> Self {
        let doc = DomNode {
            id: NodeId(0),
            kind: NodeKind::Document,
            parent: None,
            children: Vec::new(),
        };
        Self {
            nodes: vec![doc],
            document: NodeId(0),
        }
    }

    pub fn document(&self) -> NodeId {
        self.document
    }

    pub fn node(&self, id: NodeId) -> Option<&DomNode> {
        self.nodes.get(id.0)
    }

    pub fn create_element(&mut self, tag: &str) -> NodeId {
        let id = NodeId(self.nodes.len());
        self.nodes.push(DomNode {
            id,
            kind: NodeKind::Element {
                tag: tag.trim().to_ascii_lowercase(),
                attrs: HashMap::new(),
            },
            parent: None,
            children: Vec::new(),
        });
        id
    }

    pub fn create_text_node(&mut self, text: &str) -> NodeId {
        let id = NodeId(self.nodes.len());
        self.nodes.push(DomNode {
            id,
            kind: NodeKind::Text(text.to_string()),
            parent: None,
            children: Vec::new(),
        });
        id
    }

    pub fn set_attribute(&mut self, id: NodeId, name: &str, value: &str) {
        if let Some(DomNode {
            kind: NodeKind::Element { attrs, .. },
            ..
        }) = self.nodes.get_mut(id.0)
        {
            attrs.insert(name.trim().to_ascii_lowercase(), value.to_string());
        }
    }

    pub fn get_attribute(&self, id: NodeId, name: &str) -> Option<&str> {
        match self.nodes.get(id.0)?.kind {
            NodeKind::Element { ref attrs, .. } => {
                attrs.get(&name.trim().to_ascii_lowercase()).map(String::as_str)
            }
            _ => None,
        }
    }

    pub fn append_child(&mut self, parent: NodeId, child: NodeId) {
        if parent == child || parent.0 >= self.nodes.len() || child.0 >= self.nodes.len() {
            return;
        }
        if let Some(prev_parent) = self.nodes[child.0].parent.take() {
            if let Some(p_node) = self.nodes.get_mut(prev_parent.0) {
                p_node.children.retain(|&c| c != child);
            }
        }
        self.nodes[child.0].parent = Some(parent);
        self.nodes[parent.0].children.push(child);
    }

    pub fn set_text_content(&mut self, id: NodeId, text: &str) {
        if id.0 >= self.nodes.len() {
            return;
        }
        if let NodeKind::Text(ref mut existing) = self.nodes[id.0].kind {
            *existing = text.to_string();
            return;
        }
        let old_children = std::mem::take(&mut self.nodes[id.0].children);
        for child in old_children {
            if let Some(c_node) = self.nodes.get_mut(child.0) {
                c_node.parent = None;
            }
        }
        if !text.is_empty() {
            let text_id = self.create_text_node(text);
            self.append_child(id, text_id);
        }
    }

    pub fn query_selector(&self, selector: &str) -> Option<NodeId> {
        self.query_selector_from(self.document, selector)
    }

    pub fn query_selector_from(&self, root: NodeId, selector: &str) -> Option<NodeId> {
        self.query_selector_all_from(root, selector).into_iter().next()
    }

    pub fn query_selector_all(&self, selector: &str) -> Vec<NodeId> {
        self.query_selector_all_from(self.document, selector)
    }

    pub fn query_selector_all_from(&self, root: NodeId, selector: &str) -> Vec<NodeId> {
        let parts: Vec<CompoundSelector> = selector
            .split_whitespace()
            .filter_map(CompoundSelector::parse)
            .collect();
        if parts.is_empty() {
            return Vec::new();
        }
        let mut results = Vec::new();
        self.collect_descendants(root, &mut results);
        results
            .into_iter()
            .filter(|&id| self.matches_chain(id, root, &parts))
            .collect()
    }

    pub fn extract_visible_text(&self, root: NodeId) -> String {
        let mut chunks = Vec::new();
        self.collect_visible_text(root, &mut chunks);
        chunks.join(" ")
    }

    fn collect_descendants(&self, current: NodeId, out: &mut Vec<NodeId>) {
        let Some(node) = self.nodes.get(current.0) else {
            return;
        };
        for &child in &node.children {
            out.push(child);
            self.collect_descendants(child, out);
        }
    }

    fn matches_chain(&self, candidate: NodeId, root: NodeId, chain: &[CompoundSelector]) -> bool {
        let Some((last, rest)) = chain.split_last() else {
            return false;
        };
        if !self.matches_compound(candidate, last) {
            return false;
        }
        if rest.is_empty() {
            return true;
        }
        let mut ancestor = self.nodes.get(candidate.0).and_then(|n| n.parent);
        let mut idx = rest.len();
        while let Some(curr) = ancestor {
            if self.matches_compound(curr, &rest[idx - 1]) {
                idx -= 1;
                if idx == 0 {
                    return true;
                }
            }
            if curr == root {
                break;
            }
            ancestor = self.nodes.get(curr.0).and_then(|n| n.parent);
        }
        false
    }

    fn matches_compound(&self, id: NodeId, sel: &CompoundSelector) -> bool {
        let Some(DomNode {
            kind: NodeKind::Element { tag, attrs },
            ..
        }) = self.nodes.get(id.0)
        else {
            return false;
        };
        if let Some(ref wanted_tag) = sel.tag {
            if tag != wanted_tag {
                return false;
            }
        }
        if let Some(ref wanted_id) = sel.id {
            if attrs.get("id").map(String::as_str) != Some(wanted_id.as_str()) {
                return false;
            }
        }
        if !sel.classes.is_empty() {
            let present: Vec<&str> = attrs
                .get("class")
                .map(|c| c.split_whitespace().collect())
                .unwrap_or_default();
            for cls in &sel.classes {
                if !present.contains(&cls.as_str()) {
                    return false;
                }
            }
        }
        true
    }

    fn is_hidden_element(tag: &str, attrs: &HashMap<String, String>) -> bool {
        if matches!(tag, "script" | "style" | "noscript" | "template" | "svg") {
            return true;
        }
        if attrs.contains_key("hidden") {
            return true;
        }
        if attrs
            .get("aria-hidden")
            .map(|v| v.trim().eq_ignore_ascii_case("true"))
            .unwrap_or(false)
        {
            return true;
        }
        if let Some(style) = attrs.get("style") {
            let compact: String = style
                .to_ascii_lowercase()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if compact.contains("display:none") || compact.contains("visibility:hidden") {
                return true;
            }
        }
        false
    }

    fn collect_visible_text(&self, id: NodeId, out: &mut Vec<String>) {
        let Some(node) = self.nodes.get(id.0) else {
            return;
        };
        match &node.kind {
            NodeKind::Document => {
                for &child in &node.children {
                    self.collect_visible_text(child, out);
                }
            }
            NodeKind::Element { tag, attrs } => {
                if Self::is_hidden_element(tag, attrs) {
                    return;
                }
                for &child in &node.children {
                    self.collect_visible_text(child, out);
                }
            }
            NodeKind::Text(raw) => {
                let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
                if !normalized.is_empty() {
                    out.push(normalized);
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
struct CompoundSelector {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
}

impl CompoundSelector {
    fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.is_empty() {
            return None;
        }
        let mut tag = None;
        let mut id = None;
        let mut classes = Vec::new();
        let mut mode = 't';
        let mut buf = String::new();

        let flush = |mode: char,
                     buf: &mut String,
                     tag: &mut Option<String>,
                     id: &mut Option<String>,
                     classes: &mut Vec<String>| {
            if buf.is_empty() {
                return;
            }
            let val = std::mem::take(buf);
            match mode {
                't' => *tag = Some(val.to_ascii_lowercase()),
                '#' => *id = Some(val),
                '.' => classes.push(val),
                _ => {}
            }
        };

        for ch in s.chars() {
            if ch == '#' || ch == '.' {
                flush(mode, &mut buf, &mut tag, &mut id, &mut classes);
                mode = ch;
            } else {
                buf.push(ch);
            }
        }
        flush(mode, &mut buf, &mut tag, &mut id, &mut classes);

        if tag.is_none() && id.is_none() && classes.is_empty() {
            None
        } else {
            Some(Self { tag, id, classes })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_tree_queries_selectors_and_skips_hidden_nodes() {
        let mut tree = DomTree::new();
        let doc = tree.document();
        let main = tree.create_element("main");
        tree.set_attribute(main, "id", "conteudo");
        tree.append_child(doc, main);

        let title = tree.create_element("h1");
        tree.set_attribute(title, "class", "titulo destaque");
        tree.set_text_content(title, "Resumo limpo");
        tree.append_child(main, title);

        let hidden_box = tree.create_element("div");
        tree.set_attribute(hidden_box, "style", "display: none");
        tree.set_text_content(hidden_box, "Menu oculto");
        tree.append_child(main, hidden_box);

        let aria_hidden = tree.create_element("span");
        tree.set_attribute(aria_hidden, "aria-hidden", "true");
        tree.set_text_content(aria_hidden, "Icone duplicado");
        tree.append_child(main, aria_hidden);

        let script = tree.create_element("script");
        tree.set_text_content(script, "window.__SECRET = 1;");
        tree.append_child(main, script);

        let para = tree.create_element("p");
        tree.set_text_content(para, "Texto visivel para o agente.");
        tree.append_child(main, para);

        assert_eq!(tree.query_selector("#conteudo"), Some(main));
        assert_eq!(tree.query_selector("main h1.titulo"), Some(title));
        assert_eq!(tree.query_selector_all(".destaque"), vec![title]);
        assert_eq!(
            tree.extract_visible_text(main),
            "Resumo limpo Texto visivel para o agente."
        );
    }
}
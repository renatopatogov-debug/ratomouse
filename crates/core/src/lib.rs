//! Lógica independente de plataforma: layout das telas e decisão de borda.

use megazord_protocol::Edge;

pub type ClientId = String;

/// Vizinhança de uma tela: quem fica em cada borda.
#[derive(Debug, Clone, Default)]
pub struct Neighbors {
    pub left: Option<ClientId>,
    pub right: Option<ClientId>,
    pub top: Option<ClientId>,
    pub bottom: Option<ClientId>,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    /// Vizinhos da tela local (servidor).
    pub local: Neighbors,
}

impl Layout {
    pub fn neighbor(&self, edge: Edge) -> Option<&ClientId> {
        match edge {
            Edge::Left => self.local.left.as_ref(),
            Edge::Right => self.local.right.as_ref(),
            Edge::Top => self.local.top.as_ref(),
            Edge::Bottom => self.local.bottom.as_ref(),
        }
    }
}

/// Detecta se o cursor tocou a borda da tela (largura x altura).
pub fn hit_edge(x: i32, y: i32, width: i32, height: i32) -> Option<Edge> {
    if x <= 0 {
        Some(Edge::Left)
    } else if x >= width - 1 {
        Some(Edge::Right)
    } else if y <= 0 {
        Some(Edge::Top)
    } else if y >= height - 1 {
        Some(Edge::Bottom)
    } else {
        None
    }
}

/// Estado: o input está indo para a tela local ou para um cliente?
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Focus {
    Local,
    Remote(ClientId),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_detection() {
        assert_eq!(hit_edge(0, 500, 1920, 1080), Some(Edge::Left));
        assert_eq!(hit_edge(1919, 500, 1920, 1080), Some(Edge::Right));
        assert_eq!(hit_edge(500, 500, 1920, 1080), None);
    }
}

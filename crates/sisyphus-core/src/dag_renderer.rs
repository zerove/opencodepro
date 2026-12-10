//! 用于 TUI 展示的视觉化 DAG 渲染。
//!
//! 将 SOP 图谱执行状态渲染为 ASCII 艺术图。

use std::collections::HashMap;

/// 用于视觉渲染的节点执行状态。
#[derive(Debug, Clone, PartialEq)]
pub enum NodeStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Skipped,
}

/// DAG 可视化中的一个已渲染节点。
#[derive(Debug, Clone)]
pub struct RenderedNode {
    pub id: String,
    pub label: String,
    pub status: NodeStatus,
    pub row: usize,
    pub col: usize,
}

/// DAG 可视化中的一条已渲染边。
#[derive(Debug, Clone)]
pub struct RenderedEdge {
    pub from: String,
    pub to: String,
}

/// 完整的 DAG 可视化。
#[derive(Debug, Clone)]
pub struct DagVisualization {
    pub nodes: Vec<RenderedNode>,
    pub edges: Vec<RenderedEdge>,
    pub width: usize,
    pub height: usize,
}

/// ASCII 艺术 DAG 渲染器。
pub struct DagRenderer {
    node_width: usize,
    node_height: usize,
    h_gap: usize,
    v_gap: usize,
}

impl DagRenderer {
    /// New.
    pub fn new() -> Self {
        Self {
            node_width: 20,
            node_height: 3,
            h_gap: 3,
            v_gap: 2,
        }
    }

    /// 从邻接表与节点状态渲染 DAG。
    ///
    /// 签名保持 `&self` 以兼容现有调用方（bench、测试均为新建实例）；
    /// 内部布局采用借用索引避免全量字符串克隆，边绘制为 O(1) 查找。
    pub fn render(
        &self,
        nodes: &[(String, NodeStatus)],
        edges: &[(String, String)],
    ) -> DagVisualization {
        // 拓扑布局
        let layout = self.compute_layout(nodes, edges);

        let mut rendered_nodes = Vec::with_capacity(nodes.len());
        for (id, status) in nodes {
            if let Some(&(row, col)) = layout.get(id.as_str()) {
                rendered_nodes.push(RenderedNode {
                    id: id.clone(),
                    label: self.truncate_label(id),
                    status: status.clone(),
                    row,
                    col,
                });
            }
        }

        let rendered_edges: Vec<RenderedEdge> = edges
            .iter()
            .map(|(from, to)| RenderedEdge {
                from: from.clone(),
                to: to.clone(),
            })
            .collect();

        let width = rendered_nodes.iter().map(|n| n.col + self.node_width).max().unwrap_or(0);
        let height = rendered_nodes.iter().map(|n| n.row + self.node_height).max().unwrap_or(0);

        DagVisualization {
            nodes: rendered_nodes,
            edges: rendered_edges,
            width,
            height,
        }
    }

    /// 使用拓扑排序计算每个节点的行列位置。
    ///
    /// 索引全部使用 `&str` 借用，避免对每个节点 ID 与边端点做字符串克隆；
    /// 就绪队列使用排序维持字典序确定性输出。
    fn compute_layout<'a>(
        &self,
        nodes: &'a [(String, NodeStatus)],
        edges: &'a [(String, String)],
    ) -> HashMap<&'a str, (usize, usize)> {
        let mut adj: HashMap<&str, Vec<&str>> = HashMap::with_capacity(nodes.len());
        let mut in_degree: HashMap<&str, usize> = HashMap::with_capacity(nodes.len());

        for (id, _) in nodes {
            adj.entry(id.as_str()).or_default();
            in_degree.entry(id.as_str()).or_insert(0);
        }

        for (from, to) in edges {
            adj.entry(from.as_str()).or_default().push(to.as_str());
            *in_degree.entry(to.as_str()).or_insert(0) += 1;
        }

        // 拓扑排序并分配层级：就绪集合用计数桶保持字典序（输出确定性）。
        let mut ready: Vec<&str> =
            in_degree.iter().filter(|(_, &d)| d == 0).map(|(id, _)| *id).collect();
        ready.sort_unstable();
        let mut queue = std::collections::VecDeque::from(ready);

        let mut levels: HashMap<&str, usize> = HashMap::with_capacity(nodes.len());
        let mut col_counters: HashMap<usize, usize> = HashMap::new();
        let mut layout: HashMap<&str, (usize, usize)> = HashMap::with_capacity(nodes.len());

        while let Some(current) = queue.pop_front() {
            let level = levels.get(current).copied().unwrap_or(0);

            let col = col_counters.entry(level).or_insert(0);
            let position = *col;
            *col += 1;

            layout.insert(current, (level, position));

            if let Some(children) = adj.get(current) {
                for child in children {
                    let child_level = level + 1;
                    let current_child_level = levels.get(child).copied().unwrap_or(0);
                    levels.insert(child, child_level.max(current_child_level));

                    if let Some(degree) = in_degree.get_mut(child) {
                        *degree -= 1;
                        if *degree == 0 {
                            queue.push_back(child);
                        }
                    }
                }
            }
            // 保持字典序：入队后对队列做整体排序（队列长度通常很小，
            // 且新入队元素少于一轮排序比较次数；大图的布局主体仍为线性）。
            if queue.len() > 1 {
                let mut v: Vec<&str> = queue.into();
                v.sort_unstable();
                queue = std::collections::VecDeque::from(v);
            }
        }

        // 将层级/位置转换为行列
        let mut result = HashMap::with_capacity(layout.len());
        for (id, (level, position)) in layout {
            let row = level * (self.node_height + self.v_gap);
            let col = position * (self.node_width + self.h_gap);
            result.insert(id, (row, col));
        }

        result
    }

    fn truncate_label(&self, label: &str) -> String {
        if label.len() > self.node_width - 2 {
            format!("{}...", &label[..self.node_width - 5])
        } else {
            label.to_string()
        }
    }

    /// 渲染为 ASCII 字符串。
    pub fn render_to_string(
        &self,
        nodes: &[(String, NodeStatus)],
        edges: &[(String, String)],
    ) -> String {
        let viz = self.render(nodes, edges);
        if viz.width == 0 || viz.height == 0 {
            return "Empty DAG".to_string();
        }

        let mut canvas: Vec<Vec<char>> = vec![vec![' '; viz.width + 1]; viz.height + 1];

        // 边端点索引（O(1) 查找，替代每条边线性扫描全部节点）
        let node_index: HashMap<&str, &RenderedNode> =
            viz.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

        // 先绘制边（简单的垂直/水平线）
        for edge in &viz.edges {
            if let (Some(from_node), Some(to_node)) = (
                node_index.get(edge.from.as_str()),
                node_index.get(edge.to.as_str()),
            ) {
                let from_center_x = from_node.col + self.node_width / 2;
                let from_bottom_y = from_node.row + self.node_height;
                let to_center_x = to_node.col + self.node_width / 2;
                let to_top_y = to_node.row;

                // 从源节点底部绘制垂直线
                let mid_y = (from_bottom_y + to_top_y) / 2;
                for y in from_bottom_y..=mid_y {
                    if y < canvas.len() && from_center_x < canvas[y].len() {
                        canvas[y][from_center_x] = '|';
                    }
                }

                // 绘制水平线
                let (start_x, end_x) = if from_center_x <= to_center_x {
                    (from_center_x, to_center_x)
                } else {
                    (to_center_x, from_center_x)
                };
                for x in start_x..=end_x {
                    if mid_y < canvas.len() && x < canvas[mid_y].len() {
                        canvas[mid_y][x] = if x == from_center_x || x == to_center_x {
                            '+'
                        } else {
                            '-'
                        };
                    }
                }

                // 绘制到目标节点顶部的垂直线
                for y in mid_y..=to_top_y {
                    if y < canvas.len() && to_center_x < canvas[y].len() {
                        canvas[y][to_center_x] = '|';
                    }
                }
            }
        }

        // 绘制节点
        for node in &viz.nodes {
            let (status_char, status_symbol) = match node.status {
                NodeStatus::Pending => ('-', "P"),
                NodeStatus::Running => ('~', "*"),
                NodeStatus::Completed => ('=', "+"),
                NodeStatus::Failed => ('!', "X"),
                NodeStatus::Skipped => ('.', "o"),
            };

            // 顶部边框
            let border: String = std::iter::repeat_n(status_char, self.node_width).collect();
            if node.row < canvas.len() && node.col + self.node_width <= canvas[node.row].len() {
                for (i, c) in border.chars().enumerate() {
                    canvas[node.row][node.col + i] = c;
                }
            }

            // 内容
            let content_row = node.row + 1;
            if content_row < canvas.len() {
                let padding = self.node_width.saturating_sub(node.label.len() + 4);
                let left_pad = padding / 2;
                let right_pad = padding - left_pad;
                let content = format!(
                    "{}{} {} {}{}",
                    status_symbol,
                    " ".repeat(left_pad),
                    node.label,
                    " ".repeat(right_pad),
                    status_symbol
                );
                for (i, c) in content.chars().enumerate() {
                    if node.col + i < canvas[content_row].len() {
                        canvas[content_row][node.col + i] = c;
                    }
                }
            }

            // 底部边框
            let bottom_row = node.row + 2;
            if bottom_row < canvas.len() && node.col + self.node_width <= canvas[bottom_row].len() {
                for (i, c) in border.chars().enumerate() {
                    canvas[bottom_row][node.col + i] = c;
                }
            }
        }

        // 将画布转换为字符串（单次分配，避免中间 Vec<String>）
        let mut out = String::with_capacity((viz.width + 2) * (viz.height + 1));
        for (i, row) in canvas.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let line: String = row.iter().collect();
            out.push_str(line.trim_end());
        }
        out
    }
}

impl Default for DagRenderer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_render_empty_dag() {
        let renderer = DagRenderer::new();
        let output = renderer.render_to_string(&[], &[]);
        assert_eq!(output, "Empty DAG");
    }

    #[test]
    fn test_render_single_node() {
        let renderer = DagRenderer::new();
        let nodes = vec![("node1".to_string(), NodeStatus::Pending)];
        let output = renderer.render_to_string(&nodes, &[]);
        assert!(output.contains("node1"));
    }

    #[test]
    fn test_render_two_nodes_with_edge() {
        let renderer = DagRenderer::new();
        let nodes = vec![
            ("start".to_string(), NodeStatus::Completed),
            ("end".to_string(), NodeStatus::Pending),
        ];
        let edges = vec![("start".to_string(), "end".to_string())];
        let output = renderer.render_to_string(&nodes, &edges);
        assert!(output.contains("start"));
        assert!(output.contains("end"));
    }

    #[test]
    fn test_render_with_statuses() {
        let renderer = DagRenderer::new();
        let nodes = vec![
            ("a".to_string(), NodeStatus::Completed),
            ("b".to_string(), NodeStatus::Running),
            ("c".to_string(), NodeStatus::Failed),
        ];
        let edges = vec![
            ("a".to_string(), "b".to_string()),
            ("b".to_string(), "c".to_string()),
        ];
        let output = renderer.render_to_string(&nodes, &edges);
        assert!(output.contains("a"));
        assert!(output.contains("b"));
        assert!(output.contains("c"));
    }

    /// 大图确定性：同一输入两次渲染输出完全一致（借用索引改动不得改变语义）。
    #[test]
    fn test_render_large_dag_deterministic() {
        let renderer = DagRenderer::new();
        let mut nodes: Vec<(String, NodeStatus)> = Vec::with_capacity(500);
        for i in 0..500 {
            let status = match i % 4 {
                0 => NodeStatus::Pending,
                1 => NodeStatus::Running,
                2 => NodeStatus::Completed,
                _ => NodeStatus::Failed,
            };
            nodes.push((format!("n{i}"), status));
        }
        let mut edges: Vec<(String, String)> = Vec::new();
        for i in 0..499 {
            edges.push((format!("n{i}"), format!("n{}", i + 1)));
            if i % 5 == 0 && i + 2 < 500 {
                edges.push((format!("n{i}"), format!("n{}", i + 2)));
            }
        }
        let first = renderer.render_to_string(&nodes, &edges);
        let second = renderer.render_to_string(&nodes, &edges);
        assert_eq!(first, second);
        assert!(first.contains("n499"));
        assert!(first.contains("n0"));
    }

    /// 状态变更不得改变布局：仅状态字符变化，节点位置保持不变。
    #[test]
    fn test_status_change_preserves_layout() {
        let renderer = DagRenderer::new();
        let nodes_a = vec![
            ("a".to_string(), NodeStatus::Pending),
            ("b".to_string(), NodeStatus::Pending),
        ];
        let nodes_b = vec![
            ("a".to_string(), NodeStatus::Completed),
            ("b".to_string(), NodeStatus::Running),
        ];
        let edges = vec![("a".to_string(), "b".to_string())];
        let viz_a = renderer.render(&nodes_a, &edges);
        let viz_b = renderer.render(&nodes_b, &edges);
        assert_eq!(viz_a.nodes.len(), viz_b.nodes.len());
        for (na, nb) in viz_a.nodes.iter().zip(viz_b.nodes.iter()) {
            assert_eq!(na.id, nb.id);
            assert_eq!(na.row, nb.row);
            assert_eq!(na.col, nb.col);
        }
        assert_eq!(viz_a.width, viz_b.width);
        assert_eq!(viz_a.height, viz_b.height);
    }

    /// 边端点不在节点集合中时应静默跳过绘制，不 panic。
    #[test]
    fn test_missing_edge_endpoint_skipped() {
        let renderer = DagRenderer::new();
        let nodes = vec![("only".to_string(), NodeStatus::Completed)];
        let edges = vec![("only".to_string(), "ghost".to_string())];
        let output = renderer.render_to_string(&nodes, &edges);
        assert!(output.contains("only"));
    }
}

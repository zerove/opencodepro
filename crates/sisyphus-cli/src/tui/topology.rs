use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Paragraph},
    Frame,
};

/// 拓扑节点结构
// 死代码标记理由：本文件为可视化面板的完整数据模型，字段按面板渲染与
//   后续接线预留（置信度、令牌用量、耗时等由上层填充）；保留以便面板
//   接线时直接使用，新增字段时同样登记理由。
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct TopologyNode {
    pub id: String,
    pub name: String,
    pub status: NodeStatus,
    pub role: String,
    pub children: Vec<String>,
    pub is_expanded: bool,
    pub confidence: f32,    // 新增：置信度
    pub token_usage: usize, // 新增：Token 消耗
    pub duration_ms: u64,   // 新新增：执行耗时 (ms)
}

// 死代码标记理由：与 TopologyNode 同步保留的状态枚举，面板接线时使用。
#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)]
pub enum NodeStatus {
    Running,
    Completed,
    Failed,
    Pending,
}

/// 渲染系统架构与认知循环 DAG 拓扑可视化面板
pub fn render_topology_visualization(
    frame: &mut Frame<'_>,
    area: Rect,
    nodes: &[TopologyNode],
    selected_index: usize,
) {
    let block = Block::default()
        .title(" ⚡ Sisyphus & Agent Swarm Lanes (Stitch AI TUI) ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Rgb(0x00, 0xf0, 0xff)));

    let inner_area = block.inner(area);
    frame.render_widget(block, area);

    if nodes.is_empty() {
        let empty_msg = Paragraph::new("No topology nodes registered. System running normal.")
            .style(Style::default().fg(Color::DarkGray));
        frame.render_widget(empty_msg, inner_area);
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(3),
        ])
        .split(inner_area);

    // 1. 顶部状态摘要
    let running_count = nodes.iter().filter(|n| n.status == NodeStatus::Running).count();
    let completed_count = nodes.iter().filter(|n| n.status == NodeStatus::Completed).count();
    let failed_count = nodes.iter().filter(|n| n.status == NodeStatus::Failed).count();

    let summary_line = Line::from(vec![
        Span::styled(
            " Swarm Lanes: ",
            Style::default().add_modifier(Modifier::BOLD).fg(Color::Rgb(0x70, 0x00, 0xff)),
        ),
        Span::styled(
            format!("{}", nodes.len()),
            Style::default().fg(Color::White),
        ),
        Span::raw(" | "),
        Span::styled(
            "Active: ",
            Style::default().fg(Color::Rgb(0x00, 0xff, 0x66)),
        ),
        Span::styled(
            format!("{running_count}"),
            Style::default().fg(Color::Rgb(0x00, 0xff, 0x66)).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" | "),
        Span::styled(
            "Completed: ",
            Style::default().fg(Color::Rgb(0x00, 0xf0, 0xff)),
        ),
        Span::styled(
            format!("{completed_count}"),
            Style::default().fg(Color::Rgb(0x00, 0xf0, 0xff)).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" | "),
        Span::styled(
            "Failed: ",
            Style::default().fg(Color::Rgb(0xff, 0x55, 0x55)),
        ),
        Span::styled(
            format!("{failed_count}"),
            Style::default().fg(Color::Rgb(0xff, 0x55, 0x55)).add_modifier(Modifier::BOLD),
        ),
    ]);
    let summary_para =
        Paragraph::new(summary_line).block(Block::default().borders(Borders::BOTTOM));
    frame.render_widget(summary_para, chunks[0]);

    // 2. 中部节点树状/网格拓扑列表
    let mut list_lines = Vec::new();
    for (idx, node) in nodes.iter().enumerate() {
        let is_selected = idx == selected_index;
        let status_symbol = match node.status {
            NodeStatus::Running => "⚡ [RUNNING]",
            NodeStatus::Completed => "✔ [DONE]",
            NodeStatus::Failed => "✘ [FAIL]",
            NodeStatus::Pending => "· [PENDING]",
        };
        let status_color = match node.status {
            NodeStatus::Running => Color::Green,
            NodeStatus::Completed => Color::Blue,
            NodeStatus::Failed => Color::Red,
            NodeStatus::Pending => Color::DarkGray,
        };

        let prefix = if is_selected { " ▸ " } else { "   " };
        let line_style = if is_selected {
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD | Modifier::REVERSED)
        } else {
            Style::default().fg(Color::White)
        };

        list_lines.push(Line::from(vec![
            Span::styled(prefix, line_style),
            Span::styled(format!("{:<16}", node.name), line_style),
            Span::raw(" "),
            Span::styled(
                status_symbol,
                Style::default().fg(status_color).add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!(
                " (Role: {}, Conf: {:.0}%, Tokens: {}, {}ms)",
                node.role,
                node.confidence * 100.0,
                node.token_usage,
                node.duration_ms
            )),
        ]));

        // 展示子节点连线
        if node.is_expanded {
            for child in &node.children {
                list_lines.push(Line::from(vec![
                    Span::raw("       └── 🔗 "),
                    Span::styled(child, Style::default().fg(Color::DarkGray)),
                ]));
            }
        }
    }

    let topo_para = Paragraph::new(Text::from(list_lines))
        .block(Block::default().borders(Borders::NONE))
        .scroll((0, 0));
    frame.render_widget(topo_para, chunks[1]);

    // 3. 底部快捷键提示
    let help_line = Line::from(vec![
        Span::styled(
            " [↑/↓] ",
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ),
        Span::raw("Select Node  "),
        Span::styled(
            " [Space] ",
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ),
        Span::raw("Expand  "),
        Span::styled(
            " [P] ",
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ),
        Span::raw("Pause/Resume  "),
        Span::styled(
            " [Enter] ",
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ),
        Span::raw("Inspect Details  "),
        Span::styled(
            " [Esc] ",
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ),
        Span::raw("Close Topology"),
    ]);
    let help_para = Paragraph::new(help_line).block(Block::default().borders(Borders::TOP));
    frame.render_widget(help_para, chunks[2]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_topology_node_expansion_toggle() {
        let mut node = TopologyNode {
            id: "node-1".into(),
            name: "Core Engine".into(),
            status: NodeStatus::Running,
            role: "Engine".into(),
            children: vec!["sub-1".into()],
            is_expanded: false,
            confidence: 0.95,
            token_usage: 1200,
            duration_ms: 300,
        };

        assert!(!node.is_expanded);
        node.is_expanded = !node.is_expanded;
        assert!(node.is_expanded);
        node.is_expanded = !node.is_expanded;
        assert!(!node.is_expanded);
    }

    #[test]
    fn render_topology_empty_and_real_state_not_sample() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();

        // empty: no panic, no invented sample nodes
        term.draw(|f| render_topology_visualization(f, f.area(), &[], 0)).unwrap();

        let nodes = vec![TopologyNode {
            id: "goal:g".into(),
            name: "real".into(),
            status: NodeStatus::Completed,
            role: "goal".into(),
            children: vec![],
            is_expanded: false,
            confidence: 0.99,
            token_usage: 500,
            duration_ms: 120,
        }];
        term.draw(|f| render_topology_visualization(f, f.area(), &nodes, 0)).unwrap();

        let s = term.backend().to_string();
        assert!(s.contains("real"));
        assert!(s.contains("99%"));
        assert!(s.contains("500"));
        assert!(s.contains("120ms"));
        assert!(!s.contains("DAG Executor")); // not hardcoded sample node
    }

    #[test]
    fn test_topology_node_pause_state_rendering() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut term = Terminal::new(TestBackend::new(90, 24)).unwrap();
        let nodes = vec![TopologyNode {
            id: "lane-p".into(),
            name: "paused-lane".into(),
            status: NodeStatus::Pending,
            role: "worker".into(),
            children: vec![],
            is_expanded: false,
            confidence: 0.90,
            token_usage: 800,
            duration_ms: 200,
        }];
        term.draw(|f| render_topology_visualization(f, f.area(), &nodes, 0)).unwrap();
        let s = term.backend().to_string();
        assert!(s.contains("paused-lane"));
        assert!(s.contains("PENDING"));
        assert!(s.contains("90%"));
    }
}

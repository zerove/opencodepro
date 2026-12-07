# Sisyphus Cognitive Engine — Stitch AI UI Design Spec

## 1. Project Metadata
- **Project Name:** Sisyphus & Stitch Cognitive TUI & Web Dashboard
- **Target Platform:** Web (Axum + HTMX + SSE) & Terminal (Ratatui)
- **Primary Color Palette:**
  - Background: `#0A0E17` (Deep Obsidian)
  - Primary Accent: `#00F0FF` (Neon Cyan)
  - Secondary Accent: `#7000FF` (Neural Purple)
  - Warning/Amber: `#FFB800` (Cognitive Alert)
  - Success: `#00FF66` (💾 Knowledge Synced)

---

## 2. UI Component Blueprints

### Component 1: Top Telemetry & Persistence Bar (`HeaderNav.tsx`)
```tsx
export function HeaderNav({ syncStatus, activePhase }) {
  return (
    <header className="flex items-center justify-between px-6 py-3 bg-[#0A0E17] border-b border-[#00F0FF]/20">
      <div className="flex items-center space-x-3">
        <span className="text-[#00F0FF] font-bold text-lg">SYS-ENGINE v0.4.2</span>
        <span className="text-xs px-2 py-0.5 rounded bg-[#7000FF]/30 text-[#00F0FF]">DAG Runtime</span>
      </div>
      <div className="flex items-center space-x-6 text-sm">
        <div className="flex items-center space-x-2">
          <span className="w-2 h-2 rounded-full bg-[#00FF66] animate-pulse"></span>
          <span className="text-gray-300">💾 Knowledge Synced (Version: AtomicU64)</span>
        </div>
        <div className="text-[#00F0FF]">Active Phase: {activePhase}</div>
      </div>
    </header>
  );
}
```

### Component 2: Self-Evolving DAG Workflow Canvas (`DagCanvas.tsx`)
```tsx
export function DagCanvas({ nodes, edges }) {
  return (
    <div className="relative w-full h-[600px] bg-[#07090E] border border-gray-800 rounded-lg overflow-hidden p-6">
      <div className="absolute top-4 left-4 text-xs text-gray-400 font-mono">
        [COGNITIVE LOOP: Predict ➔ Execute ➔ Reflect ➔ Evolve]
      </div>
      {/* Interactive DAG node rendering */}
      <div className="grid grid-cols-4 gap-4 mt-8">
        {nodes.map(node => (
          <div key={node.id} className="p-4 bg-[#0F1626] border border-[#00F0FF]/40 rounded shadow-lg hover:border-[#00F0FF] transition-all">
            <div className="text-[#00F0FF] font-bold text-sm">{node.name}</div>
            <div className="text-xs text-gray-400 mt-1">Confidence: {node.confidence}</div>
            <div className="mt-3 flex items-center justify-between">
              <span className="text-[10px] px-1.5 py-0.5 bg-green-950 text-green-400 rounded">Validated</span>
              <span className="text-[10px] text-gray-500">{node.duration}</span>
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}
```

### Component 3: Agent Swarm & Terminal Panel (`SwarmPanel.tsx`)
```tsx
export function SwarmPanel({ logs }) {
  return (
    <div className="bg-[#05070B] border border-gray-800 rounded-lg p-4 font-mono text-xs">
      <div className="flex justify-between items-center mb-3 border-b border-gray-800 pb-2">
        <span className="text-[#7000FF] font-bold">AGENTS & TRACING STREAM</span>
        <span className="text-gray-500">Scope: Execution Bound</span>
      </div>
      <div className="h-48 overflow-y-auto space-y-1 text-gray-300">
        {logs.map((log, idx) => (
          <div key={idx} className="flex space-x-2">
            <span className="text-gray-500">[{log.timestamp}]</span>
            <span className={log.level === "ERROR" ? "text-red-400" : "text-cyan-400"}>{log.message}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
```

---

## 3. Deployment & Integration Path
1. **Design Export**: Save this specification into `docs/stitch-ui-design.md`.
2. **Frontend Sync**: Integrate these React/Tailwind blueprint components into `webui/` for Axum + HTMX dashboard rendering.
3. **TUI Parity**: Mirror the layout in `crates/sisyphus-cli/src/tui/` using Ratatui widgets.

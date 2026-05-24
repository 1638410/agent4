// agent4 Dashboard — aggregates FSRS, cache, MCTS, flows, and templates.
const API = '';

async function fetchJSON(url) {
    const r = await fetch(API + url);
    if (!r.ok) throw new Error(`${r.status} ${r.statusText}`);
    return r.json();
}

// ── Health ──
async function loadHealth() {
    try {
        const h = await fetchJSON('/api/health');
        document.getElementById('health-status').innerHTML = `<span class="badge green">${h.status}</span> v${h.version}`;
    } catch { document.getElementById('health-status').innerHTML = '<span class="badge red">offline</span>'; }
}

// ── Stats ──
async function loadStats() {
    try {
        const [fsrs, cache] = await Promise.all([
            fetchJSON('/api/fsrs/stats'),
            fetchJSON('/api/cache/stats'),
        ]);
        document.getElementById('fsrs-stats').innerHTML = `
            <div class="metric"><span>Decisions</span><span class="val">${fsrs.total_decisions}</span></div>
            <div class="metric"><span>Cache Hits</span><span class="val green">${fsrs.cache_hits}</span></div>
            <div class="metric"><span>Hit Rate</span><span class="val">${(fsrs.hit_rate * 100).toFixed(1)}%</span></div>
            <div class="metric"><span>Nodes</span><span class="val">${fsrs.node_count}</span></div>
            <div class="bar"><div class="bar-fill green" style="width:${(fsrs.hit_rate * 100).toFixed(1)}%"></div></div>
        `;
        document.getElementById('cache-stats').innerHTML = `
            <div class="metric"><span>L0 Entries / Hits</span><span class="val">${cache.l0_entries} / <span class="green">${cache.l0_hits}</span></span></div>
            <div class="metric"><span>L1 Entries / Hits</span><span class="val">${cache.l1_entries} / <span class="green">${cache.l1_hits}</span></span></div>
            <div class="metric"><span>Total Hit Rate</span><span class="val green">${(cache.hit_rate * 100).toFixed(1)}%</span></div>
            <div class="bar"><div class="bar-fill green" style="width:${(cache.hit_rate * 100).toFixed(1)}%"></div></div>
        `;
    } catch { /* stats unavailable */ }
}

// ── Flows ──
async function loadFlows() {
    try {
        const flows = await fetchJSON('/api/flows');
        const list = document.getElementById('flow-list');
        if (flows.length === 0) {
            list.innerHTML = '<div class="metric"><span>No flows yet</span></div>';
            return;
        }
        list.innerHTML = flows.map(f => `
            <div class="flow-item" title="${f.description || ''}">
                <div class="name">${f.name}</div>
                <div class="meta">${f.node_count} nodes · ${f.edge_count} edges · ${f.updated_at.slice(0,10)}</div>
            </div>
        `).join('');
    } catch { /* flows unavailable */ }
}

// ── Templates ──
async function loadTemplates() {
    try {
        const temps = await fetchJSON('/api/flows/templates');
        document.getElementById('template-list').innerHTML = temps.map(t => `
            <div class="template-item" onclick="createFromTemplate('${t.name}')">
                <div class="t-name">${t.label}</div>
                <div class="t-desc">${t.description}</div>
            </div>
        `).join('');
    } catch { /* templates unavailable */ }
}

async function createFromTemplate(name) {
    try {
        const r = await fetch(API + `/api/flows/from-template/${name}`, { method: 'POST' });
        const data = await r.json();
        document.getElementById('quick-result').innerHTML = `
            <span class="stage-badge">TEMPLATE</span> Flow <b>${name}</b> created → <code>${data.id}</code>
        `;
        loadFlows();
    } catch (e) {
        document.getElementById('quick-result').innerHTML = `<span class="badge red">${e.message}</span>`;
    }
}

// ── Quick Ask ──
async function quickAsk() {
    const input = document.getElementById('ask-input');
    const q = input.value.trim();
    if (!q) return;
    const res = document.getElementById('quick-result');
    res.innerHTML = '<span class="stage-badge">THINKING</span> …';

    try {
        const data = await fetch(API + '/v1/chat/completions', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({
                model: 'agent4',
                messages: [{ role: 'user', content: q }],
                temperature: 0.7,
                max_tokens: 1024,
            }),
        });
        const resp = await data.json();
        const ct = resp.choices?.[0]?.message?.content || 'No response';
        const sd = resp.stage0_decision || null;

        let badge = '';
        if (sd) {
            const hit = sd.cache_hit !== 'miss' ? `<span class="badge green">${sd.cache_hit}</span>` : '';
            const sc = sd.scenario ? `<span class="badge">${sd.scenario}</span>` : '';
            const d = sd.estimated_difficulty ? `<span class="badge">D=${sd.estimated_difficulty.toFixed(1)}</span>` : '';
            badge = `<div class="badges">${hit}${sc}${d}</div>`;
        }
        res.innerHTML = `${badge}<div class="response">${escapeHtml(ct)}</div>`;
    } catch (e) {
        res.innerHTML = `<span class="badge red">${e.message}</span>`;
    }
}

function escapeHtml(s) { return s.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;'); }

// ── WS (MCTS pulse) ──
let ws;
function connectWS() {
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    ws = new WebSocket(`${proto}//${location.host}/ws`);
    ws.onmessage = (e) => {
        if (e.data === 'heartbeat') return;
        try {
            const msg = JSON.parse(e.data);
            if (msg.type === 'mcts') {
                document.getElementById('mcts-status').innerHTML = `
                    <span class="badge green">MCTS live</span>
                    <span class="val">${msg.nodes?.length || 0} nodes</span>
                `;
            }
            if (msg.type === 'stats') {
                document.getElementById('ws-stats').innerHTML = `
                    <span class="badge green">WS connected</span>
                    <span>FSRS hit_rate: ${(msg.fsrs?.hit_rate * 100 || 0).toFixed(1)}%</span>
                `;
            }
        } catch { /* ignore */ }
    };
    ws.onclose = () => setTimeout(connectWS, 5000);
}
connectWS();

// ── Init ──
loadHealth();
loadStats();
loadFlows();
loadTemplates();
setInterval(loadStats, 10000);
setInterval(loadFlows, 30000);

// ── Enter to ask ──
document.getElementById('ask-input').addEventListener('keydown', (e) => {
    if (e.key === 'Enter') quickAsk();
});

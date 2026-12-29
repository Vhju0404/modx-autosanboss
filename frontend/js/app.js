(function () {
  'use strict';
  var SB = (window.SB = window.SB || {});

  SB.state = {
    version: '1.0.2-test',
    ui_port: 20369,
    hub_port: 20368,
    settings: null,
    servers: [],
    presets: [],
    proxies: [],
    rows: [],
    fleet: { hunts: [], campaigns: [], camp_summary: [], radar: [], total_online: 0, total_visible: 0, total_headless: 0, total_ram_mb: 0 },
    logs: [],
    selectedIds: {},
    activeTab: 'battle'
  };

  SB.esc = function (s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  };

  SB.fmtNum = function (n) {
    var v = Number(n || 0);
    if (v >= 1e9) return (v / 1e9).toFixed(2) + 'B';
    if (v >= 1e6) return (v / 1e6).toFixed(2) + 'M';
    if (v >= 1e3) return (v / 1e3).toFixed(1) + 'K';
    return String(Math.round(v));
  };

  // Strict UTC+7 Vietnam time formatter (never relies on host UTC+8 timezone!)
  SB.fmtVnTime = function (ms) {
    if (!ms) return '—';
    var d = new Date(Number(ms) + 7 * 3600 * 1000);
    var hh = ('0' + d.getUTCHours()).slice(-2);
    var mm = ('0' + d.getUTCMinutes()).slice(-2);
    var ss = ('0' + d.getUTCSeconds()).slice(-2);
    return hh + ':' + mm + ':' + ss;
  };

  SB.toast = function (msg) {
    var wrap = document.getElementById('toast-wrap');
    if (!wrap) return;
    var el = document.createElement('div');
    el.className = 'toast';
    el.textContent = msg;
    wrap.appendChild(el);
    setTimeout(function () {
      if (el.parentNode) el.parentNode.removeChild(el);
    }, 3200);
  };

  SB.rpc = function (method, args) {
    return fetch('/api/' + method, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ args: args || [] })
    })
      .then(function (r) { return r.json(); })
      .then(function (j) {
        if (j.error) throw new Error(j.error);
        return j.result;
      });
  };

  SB.applyTheme = function (theme) {
    var t = theme === 'light' ? 'light' : 'dark';
    document.documentElement.setAttribute('data-theme', t);
  };

  SB.renderHeaderAndStatus = function () {
    var fl = SB.state.fleet || {};
    var cfg = SB.state.settings || {};
    document.getElementById('chip-online').textContent =
      'Online: ' + (fl.total_online || 0) + ' (👁' + (fl.total_visible || 0) + ' · 👻' + (fl.total_headless || 0) + ')';
    document.getElementById('chip-ram').textContent = 'RAM: ' + (fl.total_ram_mb || 0).toFixed(1) + ' MB';
    document.getElementById('chip-camps').textContent = 'Chiến dịch: ' + ((fl.campaigns || []).length);

    var modeMap = { lock: '🔒 Kẹp Full Khu', fight: '⚔️ Gom Đấm Boss', radar: '📡 Chỉ Radar' };
    var pxMap = { direct: 'Mạng nhà', rotating: 'Proxy Xoay', static: 'Proxy Tĩnh' };
    var campTxt = (cfg.camp_enabled && cfg.camp_map_ids && cfg.camp_map_ids.length)
      ? (' · 🏕️ Camp ' + cfg.camp_map_ids.length + ' map')
      : '';
    document.getElementById('sb-mode').textContent = 'Mode: ' + (modeMap[cfg.operation_mode] || 'Kẹp Full Khu') + campTxt;
    document.getElementById('sb-proxy').textContent = 'Proxy: ' + (pxMap[cfg.proxy_mode] || 'Mạng nhà');
    document.getElementById('sb-cap').textContent = 'Captcha: ' + (cfg.captcha_api_key ? 'Đã bật' : 'Chưa đặt');
    document.getElementById('sb-ports').textContent = 'Web :' + SB.state.ui_port + ' · Hub :' + SB.state.hub_port;
    document.getElementById('sb-ver').textContent = 'MOD X H TEAM v' + SB.state.version;

    var privBtn = document.getElementById('btn-privacy');
    if (privBtn) privBtn.textContent = cfg.privacy_mode ? '🙈 Đang Ẩn Tên' : '👁 Ẩn Tên';
  };

  SB.renderAll = function () {
    SB.renderHeaderAndStatus();
    if (SB.renderBattle) SB.renderBattle();
    if (SB.renderAccounts) SB.renderAccounts();
    if (SB.renderLogs) SB.renderLogs();
  };

  function connectSSE() {
    var dot = document.getElementById('sse-dot');
    try {
      var es = new EventSource('/api/events');
      es.addEventListener('state_update', function (ev) {
        if (dot) dot.classList.add('live');
        try {
          var snap = JSON.parse(ev.data);
          SB.state.rows = snap.rows || [];
          SB.state.fleet = snap.fleet || SB.state.fleet;
          SB.state.logs = snap.logs || [];
          SB.state.ui_port = snap.ui_port || SB.state.ui_port;
          SB.state.hub_port = snap.hub_port || SB.state.hub_port;
          SB.renderAll();
        } catch (_) {}
      });
      es.onerror = function () {
        if (dot) dot.classList.remove('live');
        es.close();
        setTimeout(connectSSE, 2000);
      };
    } catch (_) {
      setTimeout(connectSSE, 2500);
    }
  }

  function initTabs() {
    var tabs = document.querySelectorAll('#nav-tabs .nav-tab');
    for (var i = 0; i < tabs.length; i++) {
      tabs[i].addEventListener('click', function () {
        var target = this.getAttribute('data-tab');
        SB.state.activeTab = target;
        var allTabs = document.querySelectorAll('#nav-tabs .nav-tab');
        for (var j = 0; j < allTabs.length; j++) {
          allTabs[j].classList.toggle('active', allTabs[j] === this);
        }
        var panels = document.querySelectorAll('.tab-panel');
        for (var k = 0; k < panels.length; k++) {
          panels[k].classList.toggle('active', panels[k].id === 'tab-' + target);
        }
      });
    }
  }

  function initTopActions() {
    document.getElementById('btn-theme').addEventListener('click', function () {
      if (!SB.state.settings) return;
      SB.state.settings.theme = SB.state.settings.theme === 'light' ? 'dark' : 'light';
      SB.applyTheme(SB.state.settings.theme);
      SB.rpc('SaveSettings', [SB.state.settings]).catch(function () {});
    });
    document.getElementById('btn-privacy').addEventListener('click', function () {
      if (!SB.state.settings) return;
      SB.state.settings.privacy_mode = !SB.state.settings.privacy_mode;
      SB.rpc('SaveSettings', [SB.state.settings])
        .then(function (s) {
          SB.state.settings = s;
          SB.renderAll();
        })
        .catch(function (e) { SB.toast('Lỗi: ' + e.message); });
    });
  }

  window.addEventListener('DOMContentLoaded', function () {
    initTabs();
    initTopActions();
    SB.rpc('GetBootstrap', [])
      .then(function (boot) {
        SB.state.version = boot.version || '1.0.0';
        SB.state.ui_port = boot.ui_port || 20369;
        SB.state.hub_port = boot.hub_port || 20368;
        SB.state.settings = boot.settings;
        SB.state.servers = boot.servers || [];
        SB.state.presets = boot.presets || [];
        SB.state.proxies = boot.proxies || [];
        SB.state.rows = boot.rows || [];
        SB.state.fleet = boot.fleet || SB.state.fleet;
        SB.state.logs = boot.logs || [];
        SB.applyTheme(SB.state.settings.theme);

        if (SB.initBattle) SB.initBattle();
        if (SB.initAccounts) SB.initAccounts();
        if (SB.initSettings) SB.initSettings();
        if (SB.initProxyLog) SB.initProxyLog();
        SB.renderAll();
        connectSSE();
      })
      .catch(function (e) {
        SB.toast('Lỗi nạp QLTK: ' + e.message);
      });
  });
})();

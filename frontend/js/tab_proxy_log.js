(function () {
  'use strict';
  var SB = (window.SB = window.SB || {});

  SB.initProxyLog = function () {
    var cfg = SB.state.settings || {};
    document.getElementById('px-rot-raw').value = cfg.rotating_proxy_raw || '';
    document.getElementById('px-rot-type').value = cfg.rotating_proxy_type || 'socks5';
    document.getElementById('px-rot-per-ip').value = String(cfg.rotating_acc_per_ip || 5);
    document.getElementById('px-static-max').value = cfg.static_max_acc_per_ip || 5;
    document.getElementById('cap-key').value = cfg.captcha_api_key || '';
    document.getElementById('cap-url').value = cfg.captcha_api_url || '';
    document.getElementById('tg-token').value = cfg.telegram_bot_token || '';
    document.getElementById('tg-chat').value = cfg.telegram_chat_id || '';
    document.getElementById('tg-enabled').checked = !!cfg.telegram_enabled;

    syncProxyModeUI(cfg.proxy_mode || 'direct');
    renderProxies();

    var pills = document.querySelectorAll('#proxy-mode-pills .mode-pill');
    for (var i = 0; i < pills.length; i++) {
      pills[i].addEventListener('click', function () {
        SB.state.settings.proxy_mode = this.getAttribute('data-pmode');
        syncProxyModeUI(SB.state.settings.proxy_mode);
      });
    }

    document.getElementById('btn-save-proxy').addEventListener('click', saveProxyAndInteg);
    document.getElementById('btn-save-integ').addEventListener('click', saveProxyAndInteg);

    document.getElementById('btn-test-rot').addEventListener('click', function () {
      var raw = document.getElementById('px-rot-raw').value.trim();
      var pt = document.getElementById('px-rot-type').value;
      var out = document.getElementById('rot-test-out');
      out.textContent = 'Đang kiểm tra...';
      SB.rpc('TestRotatingProxy', [raw, pt])
        .then(function (r) {
          out.textContent = r.status === 'live'
            ? ('✅ OK · Ping: ' + r.ping_ms + 'ms (' + (r.type || pt).toUpperCase() + ')')
            : ('❌ ' + (r.status || 'die'));
        })
        .catch(function (e) { out.textContent = '❌ ' + e.message; });
    });

    document.getElementById('btn-import-px').addEventListener('click', function () {
      var txt = document.getElementById('px-import-input').value.replace(/;/g, '\n');
      var pt = document.getElementById('px-import-type').value;
      if (!txt.trim()) return;
      SB.rpc('ImportProxies', [txt, pt]).then(function (r) {
        SB.state.proxies = r.proxies || [];
        document.getElementById('px-import-input').value = '';
        renderProxies();
        SB.toast('Đã thêm ' + r.added + ' proxy');
      });
    });

    document.getElementById('btn-test-px').addEventListener('click', function () {
      SB.toast('Đang test toàn bộ proxy tĩnh...');
      SB.rpc('TestProxies', []).then(function (r) {
        SB.state.proxies = r.proxies || [];
        renderProxies();
        SB.toast('Đã test xong proxy tĩnh');
      });
    });

    document.getElementById('btn-check-cap').addEventListener('click', function () {
      var url = document.getElementById('cap-url').value.trim();
      var key = document.getElementById('cap-key').value.trim();
      var out = document.getElementById('cap-out');
      out.textContent = 'Đang kiểm tra...';
      SB.rpc('CheckCaptchaKey', [url, key])
        .then(function (r) { out.textContent = '✅ Hợp lệ · ' + JSON.stringify(r); })
        .catch(function (e) { out.textContent = '❌ ' + e.message; });
    });

    document.getElementById('btn-test-tg').addEventListener('click', function () {
      var tok = document.getElementById('tg-token').value.trim();
      var cid = document.getElementById('tg-chat').value.trim();
      var out = document.getElementById('tg-out');
      out.textContent = 'Đang gửi...';
      SB.rpc('TestTelegram', [tok, cid])
        .then(function () { out.textContent = '✅ Đã gửi tin thử thành công!'; })
        .catch(function (e) { out.textContent = '❌ ' + e.message; });
    });

    document.getElementById('log-level-filter').addEventListener('change', SB.renderLogs);
    document.getElementById('log-search').addEventListener('input', SB.renderLogs);
    document.getElementById('btn-clear-logs').addEventListener('click', function () {
      SB.rpc('ClearLogs', []).then(function () { SB.toast('Đã xóa nhật ký'); });
    });
  };

  function syncProxyModeUI(pmode) {
    var pills = document.querySelectorAll('#proxy-mode-pills .mode-pill');
    for (var i = 0; i < pills.length; i++) {
      pills[i].classList.toggle('active', pills[i].getAttribute('data-pmode') === pmode);
    }
    document.getElementById('box-rotating').style.opacity = pmode === 'rotating' ? '1' : '0.55';
    document.getElementById('box-static').style.opacity = pmode === 'static' ? '1' : '0.55';
  }

  function saveProxyAndInteg() {
    var cfg = Object.assign({}, SB.state.settings);
    cfg.rotating_proxy_raw = document.getElementById('px-rot-raw').value.trim();
    cfg.rotating_proxy_type = document.getElementById('px-rot-type').value;
    cfg.rotating_acc_per_ip = parseInt(document.getElementById('px-rot-per-ip').value, 10) || 5;
    cfg.static_max_acc_per_ip = parseInt(document.getElementById('px-static-max').value, 10) || 5;
    cfg.captcha_api_key = document.getElementById('cap-key').value.trim();
    cfg.captcha_api_url = document.getElementById('cap-url').value.trim();
    cfg.telegram_bot_token = document.getElementById('tg-token').value.trim();
    cfg.telegram_chat_id = document.getElementById('tg-chat').value.trim();
    cfg.telegram_enabled = document.getElementById('tg-enabled').checked;

    SB.rpc('SaveSettings', [cfg])
      .then(function (s) {
        SB.state.settings = s;
        SB.renderHeaderAndStatus();
        SB.toast('💾 Đã lưu Proxy / Captcha / Telegram');
      })
      .catch(function (e) { SB.toast('Lỗi: ' + e.message); });
  }

  function renderProxies() {
    var tbody = document.getElementById('px-tbody');
    var list = SB.state.proxies || [];
    if (!list.length) {
      tbody.innerHTML = '<tr><td colspan="5" class="muted" style="text-align:center;padding:14px">Chưa có proxy tĩnh.</td></tr>';
      return;
    }
    var html = '';
    for (var i = 0; i < list.length; i++) {
      var p = list[i];
      var st = p.status === 'live'
        ? '<span class="chip chip-ok">LIVE ' + p.ping_ms + 'ms</span>'
        : (p.status ? '<span class="chip chip-err">' + SB.esc(p.status) + '</span>' : '<span class="chip chip-muted">Chưa test</span>');
      html += '<tr>'
        + '<td>' + SB.esc(p.host + ':' + p.port) + '</td>'
        + '<td>' + SB.esc((p.type || 'socks5').toUpperCase()) + '</td>'
        + '<td>' + st + '</td>'
        + '<td>' + SB.esc(p.username || '—') + '</td>'
        + '<td><button class="btn btn-xs btn-danger" data-del-px="' + SB.esc(p.id) + '">Xóa</button></td>'
        + '</tr>';
    }
    tbody.innerHTML = html;
    var btns = tbody.querySelectorAll('[data-del-px]');
    for (var j = 0; j < btns.length; j++) {
      btns[j].addEventListener('click', function () {
        SB.rpc('DeleteProxies', [[this.getAttribute('data-del-px')]]).then(function (r) {
          SB.state.proxies = r.proxies || [];
          renderProxies();
        });
      });
    }
  }

  SB.renderLogs = function () {
    var tbody = document.getElementById('log-tbody');
    if (!tbody || tbody.matches(':active')) return;
    var lv = document.getElementById('log-level-filter').value;
    var q = (document.getElementById('log-search').value || '').trim().toLowerCase();
    var list = SB.state.logs || [];
    var html = '';
    for (var i = 0; i < list.length; i++) {
      var l = list[i];
      if (lv && l.level !== lv) continue;
      if (q && (l.source + ' ' + l.message).toLowerCase().indexOf(q) === -1) continue;
      var cls = l.level === 'ERR' ? 'chip-err' : (l.level === 'WARN' ? 'chip-warn' : (l.level === 'BOSS' ? 'chip-purple' : 'chip-info'));
      html += '<tr>'
        + '<td>' + SB.fmtVnTime(l.ts_ms) + '</td>'
        + '<td><span class="chip ' + cls + '">' + SB.esc(l.level) + '</span></td>'
        + '<td><b>' + SB.esc(l.source) + '</b></td>'
        + '<td>' + SB.esc(l.message) + '</td>'
        + '</tr>';
    }
    tbody.innerHTML = html || '<tr><td colspan="4" class="muted" style="text-align:center;padding:20px">Không có dòng nhật ký nào.</td></tr>';
  };
})();

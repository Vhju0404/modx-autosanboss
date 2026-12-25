(function () {
  'use strict';
  var SB = (window.SB = window.SB || {});

  SB.initBattle = function () {
    var srvSel = document.getElementById('man-server');
    var radSrv = document.getElementById('radar-srv-filter');
    var html = '';
    var radHtml = '<option value="">Tất cả Server</option>';
    for (var i = 0; i < SB.state.servers.length; i++) {
      var s = SB.state.servers[i];
      html += '<option value="' + SB.esc(s.id) + '">' + SB.esc(s.name) + '</option>';
      radHtml += '<option value="' + SB.esc(s.id) + '">' + SB.esc(s.name) + '</option>';
    }
    srvSel.innerHTML = html;
    radSrv.innerHTML = radHtml;
    document.getElementById('man-map').innerHTML = SB.buildMapOptions(false, 92);

    var pills = document.querySelectorAll('#mode-pills .mode-pill');
    for (var j = 0; j < pills.length; j++) {
      pills[j].addEventListener('click', function () {
        if (!SB.state.settings) return;
        SB.state.settings.operation_mode = this.getAttribute('data-mode');
        SB.rpc('SaveSettings', [SB.state.settings])
          .then(function (s) {
            SB.state.settings = s;
            SB.renderBattle();
            SB.renderHeaderAndStatus();
            SB.toast('Đã đổi chế độ: ' + s.operation_mode.toUpperCase());
          })
          .catch(function (e) { SB.toast('Lỗi: ' + e.message); });
      });
    }

    document.getElementById('btn-manual-lock').addEventListener('click', function () {
      startManual('lock');
    });
    document.getElementById('btn-manual-fight').addEventListener('click', function () {
      startManual('fight');
    });
    radSrv.addEventListener('change', SB.renderBattle);
    document.getElementById('radar-search').addEventListener('input', SB.renderBattle);
  };

  function startManual(mode) {
    var srv = document.getElementById('man-server').value;
    var mid = parseInt(document.getElementById('man-map').value, 10);
    var zid = parseInt(document.getElementById('man-zone').value, 10);
    if (isNaN(mid) || isNaN(zid) || zid < 0) {
      SB.toast('Nhập Map và Khu hợp lệ (>= 0)');
      return;
    }
    var lbl = (mode === 'lock' ? 'Kẹp tay ' : 'Đấm tay ') + SB.mapName(mid) + ' K' + zid;
    SB.rpc('StartManualCampaign', [srv, mid, zid, mode, lbl, []])
      .then(function () { SB.toast('Đã phát lệnh ' + lbl + ' (' + srv.toUpperCase() + ')'); })
      .catch(function (e) { SB.toast('Lỗi: ' + e.message); });
  }

  SB.renderBattle = function () {
    var cfg = SB.state.settings || {};
    var pills = document.querySelectorAll('#mode-pills .mode-pill');
    for (var i = 0; i < pills.length; i++) {
      pills[i].classList.toggle('active', pills[i].getAttribute('data-mode') === cfg.operation_mode);
    }

    var fl = SB.state.fleet || {};
    renderCampStatus(fl.camp_summary || [], cfg);
    renderHunts(fl.hunts || []);
    renderCampaigns(fl.campaigns || []);
    renderRadar(fl.radar || []);
  };

  function renderCampStatus(list, cfg) {
    var box = document.getElementById('camp-status-bar');
    if (!box || box.matches(':active')) return;
    var mapIds = (cfg && cfg.camp_map_ids) || [];
    if (!cfg || !cfg.camp_enabled || !mapIds.length) {
      box.innerHTML = '';
      return;
    }
    if (!list.length) {
      var names = [];
      for (var i = 0; i < mapIds.length; i++) names.push('M' + mapIds[i]);
      box.innerHTML = '<div class="camp-bar"><div class="head-inline">'
        + '<span class="chip chip-info">🏕️ PRE-CAMP SẴN SÀNG</span>'
        + '<span class="muted">Đã chọn ' + mapIds.length + ' map (' + SB.esc(names.join(', ')) + ') · Khởi chạy dàn acc để tự chia map &amp; tách khu riêng.</span>'
        + '</div></div>';
      return;
    }
    var pills = '';
    for (var j = 0; j < list.length; j++) {
      var item = list[j];
      var zList = [];
      for (var k = 0; k < (item.zones || []).length; k++) zList.push('K' + item.zones[k]);
      pills += '<span class="chip chip-ok">' + SB.esc(item.server_id.toUpperCase())
        + ' · M' + item.map_id + ' (' + SB.esc(item.map_name) + '): '
        + item.accounts_count + ' acc [' + SB.esc(zList.join(', ')) + ']</span>';
    }
    box.innerHTML = '<div class="camp-bar"><div class="head-inline">'
      + '<span class="chip chip-info">🏕️ ĐANG CAMP TÁCH KHU (0ms)</span>'
      + pills
      + '</div></div>';
  }

  function renderHunts(hunts) {
    var box = document.getElementById('active-hunts-box');
    if (!box || box.matches(':active')) return;
    if (!hunts.length) {
      box.innerHTML = '';
      return;
    }
    var html = '';
    for (var i = 0; i < hunts.length; i++) {
      var h = hunts[i];
      var done = h.zones_empty + h.zones_full;
      html += '<div class="hunt-bar">'
        + '<div class="head-inline">'
        + '<span class="chip chip-warn">🔍 ĐANG DÒ</span>'
        + '<strong>' + SB.esc(h.server_id.toUpperCase()) + ' · ' + SB.esc(h.boss_name) + '</strong>'
        + '<span class="muted">M' + h.map_id + ' (' + SB.esc(h.map_name) + ')</span>'
        + '<span class="chip chip-info">Khu: ' + done + '/' + h.zones_total + ' (Full: ' + h.zones_full + ')</span>'
        + '<span class="chip chip-muted">Vòng ' + h.pass + '/' + h.max_passes + ' · ' + h.elapsed_sec + 's/' + h.ttl_sec + 's · ' + h.workers_count + ' acc</span>'
        + '</div>'
        + '<button class="btn btn-xs btn-danger" data-stop-hunt="' + SB.esc(h.hunt_id) + '">⏹ Hủy Dò</button>'
        + '</div>';
    }
    box.innerHTML = html;
    var btns = box.querySelectorAll('[data-stop-hunt]');
    for (var b = 0; b < btns.length; b++) {
      btns[b].addEventListener('click', function () {
        SB.rpc('StopHunt', [this.getAttribute('data-stop-hunt')]);
      });
    }
  }

  function renderCampaigns(camps) {
    var box = document.getElementById('active-campaigns-box');
    if (!box || box.matches(':active')) return;
    if (!camps.length) {
      box.innerHTML = '';
      return;
    }
    var html = '';
    for (var i = 0; i < camps.length; i++) {
      var c = camps[i];
      var modeBadge = c.mode === 'fight'
        ? '<span class="chip chip-err">⚔️ ĐẤM BOSS</span>'
        : (c.mode === 'radar' ? '<span class="chip chip-info">📡 RADAR</span>' : '<span class="chip chip-ok">🔒 KẸP FULL KHU</span>');
      var vipTxt = c.vip_present && c.vip_present.length
        ? '<span class="chip chip-purple">👑 VIP đã vào: ' + SB.esc(c.vip_present.join(', ')) + '</span>'
        : '<span class="chip chip-warn">Chừa ' + c.vip_reserve_slots + ' slot VIP</span>';
      var bossHtml = '';
      if (c.bosses && c.bosses.length) {
        var b0 = c.bosses[0];
        var pct = b0.max_hp > 0 ? Math.max(0, Math.min(100, Math.round((b0.hp * 100) / b0.max_hp))) : 0;
        bossHtml = '<span class="muted">Boss: <b>' + SB.esc(b0.name) + '</b> ' + SB.fmtNum(b0.hp) + '/' + SB.fmtNum(b0.max_hp) + ' (' + pct + '%) '
          + '<span class="hp-bar-wrap"><span class="hp-bar-fill" style="width:' + pct + '%"></span></span></span>';
      } else if (c.phase_grace_remaining_sec > 0) {
        bossHtml = '<span class="chip chip-warn">⏳ Giữ khu chờ nối pha: ' + c.phase_grace_remaining_sec + 's</span>';
      }
      var yieldTag = c.yield_remaining_sec > 0 ? '<span class="chip chip-warn">🔓 Đang nhả 1 slot: ' + c.yield_remaining_sec + 's</span>' : '';

      html += '<div class="camp-card">'
        + '<div class="camp-top">'
        + '<div class="camp-meta">'
        + modeBadge
        + '<strong>' + SB.esc(c.server_id.toUpperCase()) + ' · ' + SB.esc(c.label) + '</strong>'
        + '<span class="chip chip-info">M' + c.map_id + ' K' + c.zone_id + ' · ' + c.num_players + '/' + c.max_players + ' người</span>'
        + '<span class="chip chip-muted">Kẹp: ' + c.inside_count + '/' + c.target_inside + ' · Dự bị ngoài: ' + c.standby_count + '</span>'
        + vipTxt + yieldTag
        + '</div>'
        + '<div class="camp-actions">'
        + '<button class="btn btn-xs btn-warn" data-yield="' + SB.esc(c.camp_id) + '">🔓 Nhả 1 Slot (15s)</button>'
        + (c.mode !== 'fight'
            ? '<button class="btn btn-xs btn-primary" data-sw="' + SB.esc(c.camp_id) + '" data-to="fight">⚔️ Đổi Đấm</button>'
            : '<button class="btn btn-xs btn-ok" data-sw="' + SB.esc(c.camp_id) + '" data-to="lock">🔒 Đổi Kẹp</button>')
        + (c.mode === 'fight' && c.stop_hp_pct > 0
            ? '<button class="btn btn-xs btn-danger" data-finish="' + SB.esc(c.camp_id) + '">💥 Đấm Dứt Điểm</button>'
            : '')
        + '<button class="btn btn-xs btn-danger" data-stop-camp="' + SB.esc(c.camp_id) + '">⏹ Xả Khu</button>'
        + '</div>'
        + '</div>'
        + (bossHtml ? '<div>' + bossHtml + '</div>' : '')
        + '</div>';
    }
    box.innerHTML = html;

    bindCampClicks(box);
  }

  function bindCampClicks(box) {
    var yBtns = box.querySelectorAll('[data-yield]');
    for (var i = 0; i < yBtns.length; i++) {
      yBtns[i].addEventListener('click', function () {
        SB.rpc('YieldOneSlot', [this.getAttribute('data-yield'), 15])
          .then(function () { SB.toast('🔓 Đã nhả 1 slot (15s) cho Acc Chính vào!'); })
          .catch(function (e) { SB.toast('Lỗi: ' + e.message); });
      });
    }
    var swBtns = box.querySelectorAll('[data-sw]');
    for (var j = 0; j < swBtns.length; j++) {
      swBtns[j].addEventListener('click', function () {
        SB.rpc('SwitchCampaignMode', [this.getAttribute('data-sw'), this.getAttribute('data-to'), false]);
      });
    }
    var fBtns = box.querySelectorAll('[data-finish]');
    for (var k = 0; k < fBtns.length; k++) {
      fBtns[k].addEventListener('click', function () {
        SB.rpc('SwitchCampaignMode', [this.getAttribute('data-finish'), 'fight', true])
          .then(function () { SB.toast('💥 Đã bật Đấm Dứt Điểm (bỏ ngưỡng nhường Last-Hit)!'); });
      });
    }
    var stBtns = box.querySelectorAll('[data-stop-camp]');
    for (var m = 0; m < stBtns.length; m++) {
      stBtns[m].addEventListener('click', function () {
        SB.rpc('StopCampaign', [this.getAttribute('data-stop-camp')]);
      });
    }
  }

  function renderRadar(list) {
    var tbody = document.getElementById('radar-tbody');
    if (!tbody || tbody.matches(':active')) return;
    var srvF = (document.getElementById('radar-srv-filter').value || '').toLowerCase();
    var q = (document.getElementById('radar-search').value || '').trim().toLowerCase();

    var filtered = [];
    for (var i = 0; i < list.length; i++) {
      var r = list[i];
      if (srvF && r.server_id.toLowerCase() !== srvF) continue;
      if (q) {
        var hay = (r.boss_name + ' ' + r.map_name + ' ' + r.group_label).toLowerCase();
        if (hay.indexOf(q) === -1) continue;
      }
      filtered.push(r);
    }
    document.getElementById('radar-count').textContent = filtered.length + ' tin';

    if (!filtered.length) {
      tbody.innerHTML = '<tr><td colspan="8" class="muted" style="text-align:center;padding:24px">Chưa có tin Boss từ cmd=93. Khởi chạy ít nhất 1 acc là hệ thống tự nghe sóng tức thì (0ms).</td></tr>';
      return;
    }

    var stBadge = {
      sweeping: '<span class="chip chip-warn">🔍 Đang dò</span>',
      found: '<span class="chip chip-info">🎯 Thấy Boss</span>',
      locked: '<span class="chip chip-ok">🔒 Đang kẹp</span>',
      fighting: '<span class="chip chip-err">⚔️ Đang đấm</span>',
      killed: '<span class="chip chip-muted">💀 Đã diệt</span>',
      missed: '<span class="chip chip-muted">⏹ Hết vòng</span>',
      expired: '<span class="chip chip-muted">⏱ Hết hạn</span>',
      notified: '<span class="chip chip-muted">📡 Báo sóng</span>'
    };

    var html = '';
    for (var k = 0; k < filtered.length; k++) {
      var item = filtered[k];
      var loc = (item.map_id >= 0 ? 'M' + item.map_id + ' · ' : '') + item.map_name + (item.zone_id >= 0 ? ' · K' + item.zone_id : '');
      var hpTxt = item.max_hp > 0 ? SB.fmtNum(item.hp) + '/' + SB.fmtNum(item.max_hp) + ' · ' + item.num_players + '/' + item.max_players : (item.killer ? 'Kill: ' + item.killer : '—');
      var canAct = item.map_id >= 0 && item.zone_id >= 0;
      var actHtml = canAct
        ? '<button class="btn btn-xs btn-ok" data-rad-lock="' + k + '">🔒 Kẹp</button> '
          + '<button class="btn btn-xs btn-primary" data-rad-fight="' + k + '">⚔️ Đấm</button>'
        : '<span class="muted">Chưa rõ khu</span>';
      html += '<tr>'
        + '<td>' + SB.fmtVnTime(item.ts_ms) + '</td>'
        + '<td><b>' + SB.esc(item.server_id.toUpperCase()) + '</b></td>'
        + '<td><span class="chip chip-purple">' + SB.esc(item.group_label) + '</span></td>'
        + '<td><b>' + SB.esc(item.boss_name) + '</b></td>'
        + '<td>' + SB.esc(loc) + '</td>'
        + '<td>' + SB.esc(hpTxt) + '</td>'
        + '<td>' + (stBadge[item.status] || SB.esc(item.status)) + '</td>'
        + '<td>' + actHtml + '</td>'
        + '</tr>';
    }
    tbody.innerHTML = html;

    var lBtns = tbody.querySelectorAll('[data-rad-lock]');
    for (var a = 0; a < lBtns.length; a++) {
      lBtns[a].addEventListener('click', function () {
        var r = filtered[parseInt(this.getAttribute('data-rad-lock'), 10)];
        if (r) SB.rpc('StartManualCampaign', [r.server_id, r.map_id, r.zone_id, 'lock', r.boss_name, [r.boss_name]]);
      });
    }
    var fBtns = tbody.querySelectorAll('[data-rad-fight]');
    for (var b = 0; b < fBtns.length; b++) {
      fBtns[b].addEventListener('click', function () {
        var r = filtered[parseInt(this.getAttribute('data-rad-fight'), 10)];
        if (r) SB.rpc('StartManualCampaign', [r.server_id, r.map_id, r.zone_id, 'fight', r.boss_name, [r.boss_name]]);
      });
    }
  }
})();

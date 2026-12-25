(function () {
  'use strict';
  var SB = (window.SB = window.SB || {});
  var modalMode = 'single';

  function getSelectedIds() {
    var out = [];
    for (var i = 0; i < SB.state.rows.length; i++) {
      var id = SB.state.rows[i].account.id;
      if (SB.state.selectedIds[id]) out.push(id);
    }
    return out;
  }

  function updateBulkButtons() {
    var n = getSelectedIds().length;
    var delBtn = document.getElementById('btn-del-selected');
    if (delBtn) delBtn.disabled = n === 0;
  }

  SB.initAccounts = function () {
    var srvHtml = '';
    for (var i = 0; i < SB.state.servers.length; i++) {
      var s = SB.state.servers[i];
      srvHtml += '<option value="' + SB.esc(s.id) + '">' + SB.esc(s.name) + '</option>';
    }
    document.getElementById('m-srv').innerHTML = srvHtml;
    document.getElementById('imp-srv').innerHTML = srvHtml;

    document.getElementById('btn-add-acc').addEventListener('click', function () {
      openAccModal('single');
    });
    document.getElementById('btn-import-acc').addEventListener('click', function () {
      openAccModal('import');
    });
    document.getElementById('modal-acc-close').addEventListener('click', closeAccModal);
    document.getElementById('modal-acc-cancel').addEventListener('click', closeAccModal);
    document.getElementById('modal-acc-save').addEventListener('click', saveAccModal);

    document.getElementById('acc-check-all').addEventListener('change', function () {
      var chk = this.checked;
      for (var j = 0; j < SB.state.rows.length; j++) {
        SB.state.selectedIds[SB.state.rows[j].account.id] = chk;
      }
      SB.renderAccounts();
    });

    document.getElementById('btn-start-headless').addEventListener('click', function () {
      var ids = getSelectedIds();
      if (!ids.length) { SB.toast('Chọn ít nhất 1 tài khoản'); return; }
      SB.rpc('StartAccounts', [ids, false]).then(function () { SB.toast('👻 Đang khởi chạy ẩn ' + ids.length + ' acc'); });
    });
    document.getElementById('btn-start-visible').addEventListener('click', function () {
      var ids = getSelectedIds();
      if (!ids.length) { SB.toast('Chọn ít nhất 1 tài khoản'); return; }
      SB.rpc('StartAccounts', [ids, true]).then(function () { SB.toast('👁 Đang mở hiện ' + ids.length + ' acc'); });
    });
    document.getElementById('btn-stop-selected').addEventListener('click', function () {
      var ids = getSelectedIds();
      if (!ids.length) { SB.toast('Chọn ít nhất 1 tài khoản'); return; }
      SB.rpc('StopAccounts', [ids]).then(function () { SB.toast('⏹ Đã dừng ' + ids.length + ' acc'); });
    });
    document.getElementById('btn-del-selected').addEventListener('click', function () {
      var ids = getSelectedIds();
      if (!ids.length) return;
      SB.rpc('DeleteAccounts', [ids]).then(function () {
        SB.state.selectedIds = {};
        SB.toast('🗑 Đã xóa ' + ids.length + ' acc');
      });
    });
    document.getElementById('btn-apply-role').addEventListener('click', function () {
      var ids = getSelectedIds();
      if (!ids.length) { SB.toast('Chọn ít nhất 1 tài khoản'); return; }
      var role = document.getElementById('bulk-role-select').value;
      SB.rpc('SetAccountsRole', [ids, role]).then(function () {
        SB.toast('Đã đổi vai trò ' + ids.length + ' acc → ' + role);
      });
    });
    document.getElementById('btn-arrange').addEventListener('click', function () {
      SB.rpc('ArrangeWindows', []);
    });
    document.getElementById('btn-stop-all').addEventListener('click', function () {
      SB.rpc('StopAll', []).then(function () { SB.toast('⏹ Đã dừng toàn bộ dàn acc'); });
    });
  };

  function openAccModal(mode) {
    modalMode = mode;
    document.getElementById('modal-acc-title').textContent = mode === 'single' ? 'Thêm Tài Khoản' : 'Nhập Nhiều Tài Khoản';
    document.getElementById('modal-single-body').style.display = mode === 'single' ? 'grid' : 'none';
    document.getElementById('modal-import-body').style.display = mode === 'import' ? 'block' : 'none';
    document.getElementById('modal-acc').classList.add('open');
  }

  function closeAccModal() {
    document.getElementById('modal-acc').classList.remove('open');
  }

  function saveAccModal() {
    if (modalMode === 'single') {
      var acc = {
        id: '',
        username: document.getElementById('m-user').value.trim(),
        password: document.getElementById('m-pass').value,
        server_id: document.getElementById('m-srv').value,
        role: document.getElementById('m-role').value,
        proxy_id: '',
        enabled: true,
        note: ''
      };
      SB.rpc('UpsertAccount', [acc])
        .then(function () {
          document.getElementById('m-user').value = '';
          document.getElementById('m-pass').value = '';
          closeAccModal();
          SB.toast('Đã thêm tài khoản');
        })
        .catch(function (e) { SB.toast('Lỗi: ' + e.message); });
    } else {
      var text = document.getElementById('imp-text').value;
      var srv = document.getElementById('imp-srv').value;
      var role = document.getElementById('imp-role').value;
      SB.rpc('ImportAccounts', [text, srv, role])
        .then(function (r) {
          document.getElementById('imp-text').value = '';
          closeAccModal();
          SB.toast('Đã nhập ' + r.added + ' acc (bỏ qua ' + r.skipped + ')');
        })
        .catch(function (e) { SB.toast('Lỗi: ' + e.message); });
    }
  }

  SB.renderAccounts = function () {
    var tbody = document.getElementById('acc-tbody');
    if (!tbody || tbody.matches(':active')) return;
    var rows = SB.state.rows || [];
    var priv = !!(SB.state.settings && SB.state.settings.privacy_mode);
    updateBulkButtons();

    if (!rows.length) {
      tbody.innerHTML = '<tr><td colspan="10" class="muted" style="text-align:center;padding:26px">Chưa có tài khoản. Bấm <b>+ Thêm Acc</b> hoặc <b>📥 Nhập Nhiều</b> để bắt đầu.</td></tr>';
      return;
    }

    var html = '';
    for (var i = 0; i < rows.length; i++) {
      var a = rows[i].account;
      var rt = rows[i].runtime;
      var checked = SB.state.selectedIds[a.id] ? ' checked' : '';
      var dispUser = priv ? ('Acc#' + (i + 1)) : a.username;
      var roleChip = a.role === 'vip'
        ? '<span class="chip chip-purple">👑 VIP</span>'
        : (a.role === 'scout' ? '<span class="chip chip-info">📡 Scout</span>' : '<span class="chip chip-muted">Worker</span>');
      var running = rt.status === 'running' || rt.status === 'starting';
      var posTxt = rt.in_world
        ? ('M' + rt.map_id + ' · ' + rt.map_name + ' · K' + rt.zone_id + ' (' + rt.zone_players + '/' + rt.zone_max + ')')
        : (rt.detail || 'Đã dừng');
      var charTxt = rt.char_name ? (SB.esc(rt.char_name) + ' <span class="muted">NV#' + rt.task_id + '</span>') : '<span class="muted">—</span>';
      var hpTxt = rt.hp_max > 0 ? (SB.fmtNum(rt.hp) + '/' + SB.fmtNum(rt.hp_max) + ' · 🫘' + rt.bean_count) : '<span class="muted">—</span>';
      var ramTxt = rt.ram_kb > 0 ? (rt.ram_kb / 1024).toFixed(1) + ' MB' : '0 MB';

      var actBtns = running
        ? (rt.headless
            ? '<button class="btn btn-xs btn-primary" data-sw-vis="' + SB.esc(a.id) + '" title="Mở cửa sổ 0ms không mất khu">👁 Hiện 0ms</button> '
            : '<button class="btn btn-xs btn-ok" data-sw-hid="' + SB.esc(a.id) + '" title="Ẩn về nền 0ms không mất khu">👻 Ẩn 0ms</button> ')
          + '<button class="btn btn-xs btn-danger" data-stop-one="' + SB.esc(a.id) + '">⏹</button>'
        : '<button class="btn btn-xs btn-ok" data-run-hid="' + SB.esc(a.id) + '">👻 Ẩn</button> '
          + '<button class="btn btn-xs btn-primary" data-run-vis="' + SB.esc(a.id) + '">👁 Hiện</button>';

      html += '<tr>'
        + '<td><input type="checkbox" class="acc-chk" data-id="' + SB.esc(a.id) + '"' + checked + ' /></td>'
        + '<td><b>' + (i + 1) + '</b></td>'
        + '<td><div><b>' + SB.esc(dispUser) + '</b></div><div class="muted">' + SB.esc(a.server_id.toUpperCase()) + '</div></td>'
        + '<td>' + roleChip + '</td>'
        + '<td>' + charTxt + '</td>'
        + '<td>' + SB.esc(posTxt) + '</td>'
        + '<td><span class="chip ' + (running ? 'chip-info' : 'chip-muted') + '">' + SB.esc(rt.battle_role || '—') + '</span></td>'
        + '<td>' + hpTxt + '</td>'
        + '<td><div>' + SB.esc(rt.proxy_label || 'Mạng nhà') + '</div><div class="muted">' + ramTxt + '</div></td>'
        + '<td>' + actBtns + '</td>'
        + '</tr>';
    }
    tbody.innerHTML = html;

    var chks = tbody.querySelectorAll('.acc-chk');
    for (var c = 0; c < chks.length; c++) {
      chks[c].addEventListener('change', function () {
        SB.state.selectedIds[this.getAttribute('data-id')] = this.checked;
        updateBulkButtons();
      });
    }
    bindRowButtons(tbody);
  };

  function bindRowButtons(tbody) {
    var b1 = tbody.querySelectorAll('[data-sw-vis]');
    for (var i = 0; i < b1.length; i++) {
      b1[i].addEventListener('click', function () {
        SB.rpc('SwitchAccountMode', [this.getAttribute('data-sw-vis'), true]);
      });
    }
    var b2 = tbody.querySelectorAll('[data-sw-hid]');
    for (var j = 0; j < b2.length; j++) {
      b2[j].addEventListener('click', function () {
        SB.rpc('SwitchAccountMode', [this.getAttribute('data-sw-hid'), false]);
      });
    }
    var b3 = tbody.querySelectorAll('[data-run-hid]');
    for (var k = 0; k < b3.length; k++) {
      b3[k].addEventListener('click', function () {
        SB.rpc('StartAccounts', [[this.getAttribute('data-run-hid')], false]);
      });
    }
    var b4 = tbody.querySelectorAll('[data-run-vis]');
    for (var m = 0; m < b4.length; m++) {
      b4[m].addEventListener('click', function () {
        SB.rpc('StartAccounts', [[this.getAttribute('data-run-vis')], true]);
      });
    }
    var b5 = tbody.querySelectorAll('[data-stop-one]');
    for (var n = 0; n < b5.length; n++) {
      b5[n].addEventListener('click', function () {
        SB.rpc('StopAccounts', [[this.getAttribute('data-stop-one')]]);
      });
    }
  }
})();

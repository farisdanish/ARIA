/**
 * ARIA Shared Calendar Component (FullCalendar 6.x + Stitch Design Language)
 *
 * Mounts a unified, server-backed FullCalendar instance on any dashboard
 * (Admin, Staff, Student) with room & booking-type filters, status-distinct
 * event rendering, loading/empty/error states, and native dialog integration.
 */
(function (window, document) {
  'use strict';

  function getDateWithoutTime(dt) {
    const copy = new Date(dt.getTime());
    copy.setHours(0, 0, 0, 0);
    return copy;
  }

  function escapeHtml(value) {
    return String(value == null ? '' : value)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  function formatTimeRange(start, end) {
    if (!start) return '';
    const opts = { hour: '2-digit', minute: '2-digit', hour12: true };
    const startStr = start.toLocaleTimeString([], opts);
    if (!end) return startStr;
    const endStr = end.toLocaleTimeString([], opts);
    return startStr + ' – ' + endStr;
  }

  function statusClass(status) {
    const normalized = String(status || '').toLowerCase();
    if (normalized === 'ongoing') return 'aria-fc-status-ongoing';
    if (normalized === 'cancelled') return 'aria-fc-status-cancelled';
    if (normalized === 'completed') return 'aria-fc-status-completed';
    return 'aria-fc-status-upcoming';
  }

  function statusBadgeHtml(status) {
    const normalized = String(status || 'Upcoming');
    const lower = normalized.toLowerCase();
    let cls = 'bg-[#eef3fb] text-[#0d4f8c] border-[#d4e3ff]';
    if (lower === 'ongoing') {
      cls = 'bg-amber-50 text-amber-800 border-amber-200';
    } else if (lower === 'cancelled') {
      cls = 'bg-rose-50 text-rose-700 border-rose-200';
    } else if (lower === 'completed') {
      cls = 'bg-slate-100 text-slate-600 border-slate-200';
    }
    return (
      '<span class="inline-flex items-center px-2 py-0.5 rounded-full text-[11px] font-semibold border ' +
      cls +
      '">' +
      escapeHtml(normalized) +
      '</span>'
    );
  }

  function mount(rootEl, userOptions) {
    if (!rootEl) return null;
    if (typeof window.FullCalendar === 'undefined') {
      setTimeout(function () {
        mount(rootEl, userOptions);
      }, 100);
      return null;
    }

    const opts = Object.assign(
      {
        role: rootEl.dataset.role || 'student',
        endpoint: rootEl.dataset.endpoint || '/api/calendar/events',
        initialBookingType: rootEl.dataset.initialBookingType || 'all',
        enableDateClickBooking: rootEl.dataset.enableDateClick === 'true',
        discoveryTarget: rootEl.dataset.discoveryTarget || '',
      },
      userOptions || {}
    );

    const calendarEl = rootEl.querySelector('[data-calendar-canvas]');
    if (!calendarEl) return null;

    const roomSelect = rootEl.querySelector('[data-calendar-room-filter]');
    const typePills = Array.from(rootEl.querySelectorAll('[data-calendar-type-pill]'));
    const loadingEl = rootEl.querySelector('[data-calendar-loading]');
    const emptyEl = rootEl.querySelector('[data-calendar-empty]');
    const errorEl = rootEl.querySelector('[data-calendar-error]');
    const retryBtn = rootEl.querySelector('[data-calendar-retry]');
    const detailDialog = rootEl.querySelector('[data-calendar-detail-dialog]');
    const detailBody = rootEl.querySelector('[data-calendar-detail-body]');

    let activeType = opts.initialBookingType;
    let activeRoomId = roomSelect ? roomSelect.value : 'all';

    function setLoading(isLoading) {
      if (loadingEl) loadingEl.classList.toggle('hidden', !isLoading);
    }

    function setEmpty(isEmpty) {
      if (emptyEl) emptyEl.classList.toggle('hidden', !isEmpty);
    }

    function setError(message) {
      if (!errorEl) return;
      if (message) {
        const msgNode = errorEl.querySelector('[data-calendar-error-message]');
        if (msgNode) msgNode.textContent = message;
        errorEl.classList.remove('hidden');
      } else {
        errorEl.classList.add('hidden');
      }
    }

    function updateTypePillsUI() {
      typePills.forEach(function (btn) {
        const isActive = btn.dataset.calendarTypePill === activeType;
        btn.setAttribute('aria-pressed', isActive ? 'true' : 'false');
        btn.classList.toggle('bg-[#0d4f8c]', isActive);
        btn.classList.toggle('text-white', isActive);
        btn.classList.toggle('shadow-xs', isActive);
        btn.classList.toggle('text-[#4c5a73]', !isActive);
        btn.classList.toggle('hover:text-[#172033]', !isActive);
      });
    }

    function openDetailDialog(event) {
      if (!detailDialog || !detailBody) return;
      const props = event.extendedProps || {};
      const isEventHall = props.booking_type === 'event';
      const typeLabel = isEventHall ? 'Event Hall Booking' : 'Room Booking';
      const typeBadgeClass = isEventHall
        ? 'bg-teal-50 text-teal-800 border-teal-200'
        : 'bg-[#eef3fb] text-[#0d4f8c] border-[#d4e3ff]';

      let html =
        '<div class="space-y-4">' +
        '<div class="flex flex-wrap items-center gap-2">' +
        '<span class="inline-flex items-center px-2.5 py-0.5 rounded-full text-[11px] font-semibold border ' +
        typeBadgeClass +
        '">' +
        escapeHtml(typeLabel) +
        '</span>' +
        statusBadgeHtml(props.status) +
        '</div>' +
        '<div>' +
        '<h4 class="font-display text-base font-bold text-[#172033]">' +
        escapeHtml(props.room_name || event.title) +
        '</h4>' +
        '<p class="text-xs text-[#4c5a73] mt-1 tabular-nums">' +
        escapeHtml(event.start ? event.start.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric', year: 'numeric' }) : '') +
        ' &middot; ' +
        escapeHtml(formatTimeRange(event.start, event.end)) +
        '</p>' +
        '</div>';

      if (!props.redacted) {
        if (props.purpose) {
          html +=
            '<div class="rounded-lg bg-[#f4f7fb] border border-[#dce4ef] p-3">' +
            '<div class="text-[11px] font-semibold uppercase tracking-wider text-[#4c5a73]">Purpose</div>' +
            '<div class="text-sm text-[#172033] mt-0.5">' +
            escapeHtml(props.purpose) +
            '</div></div>';
        }
        if (props.owner_id || props.checkin_method) {
          html += '<div class="grid grid-cols-2 gap-3 text-xs">';
          if (props.owner_id) {
            html +=
              '<div class="rounded-lg border border-[#dce4ef] p-2.5">' +
              '<div class="text-[11px] text-[#4c5a73]">Booked By</div>' +
              '<div class="font-semibold text-[#172033] mt-0.5">' +
              escapeHtml(props.owner_id) +
              '</div></div>';
          }
          if (props.checkin_method) {
            html +=
              '<div class="rounded-lg border border-[#dce4ef] p-2.5">' +
              '<div class="text-[11px] text-[#4c5a73]">Check-In</div>' +
              '<div class="font-semibold text-[#172033] mt-0.5">' +
              escapeHtml(props.checkin_method) +
              '</div></div>';
          }
          html += '</div>';
        }
      } else {
        html +=
          '<p class="text-xs text-[#4c5a73] rounded-lg bg-[#f4f7fb] border border-[#dce4ef] p-3">' +
          'This time slot is reserved by another campus user. Personal booking details are hidden.' +
          '</p>';
      }

      if (opts.role === 'admin') {
        const manageHref = isEventHall ? '/ManageEBookings' : '/ManageRBookings';
        html +=
          '<div class="pt-2 flex justify-end">' +
          '<a href="' +
          manageHref +
          '" class="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-xs font-semibold bg-[#0d4f8c] text-white hover:bg-[#08335a] transition">' +
          'Open in Booking Manager' +
          '</a></div>';
      } else if (props.is_own) {
        html +=
          '<div class="pt-2 flex justify-end">' +
          '<a href="/MyBookings" class="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-xs font-semibold bg-[#0d4f8c] text-white hover:bg-[#08335a] transition">' +
          'Manage My Bookings' +
          '</a></div>';
      }

      html += '</div>';
      detailBody.innerHTML = html;
      if (!detailDialog.open && typeof detailDialog.showModal === 'function') {
        detailDialog.showModal();
      }
    }

    const calendar = new window.FullCalendar.Calendar(calendarEl, {
      initialView: window.innerWidth < 768 ? 'dayGridMonth' : 'timeGridWeek',
      slotMinTime: '08:00:00',
      slotMaxTime: '22:00:00',
      allDaySlot: false,
      nowIndicator: true,
      eventDisplay: 'block',
      selectable: opts.enableDateClickBooking,
      height: 'auto',
      headerToolbar: {
        left: 'prev,next today',
        center: 'title',
        right: window.innerWidth < 768 ? 'dayGridMonth,timeGridDay' : 'timeGridWeek,dayGridMonth,timeGridDay',
      },
      buttonText: {
        today: 'Today',
        week: 'Week',
        month: 'Month',
        day: 'Day',
      },
      eventClassNames: function (arg) {
        const props = arg.event.extendedProps || {};
        const classes = ['aria-fc-event'];
        classes.push(props.booking_type === 'event' ? 'aria-fc-type-event' : 'aria-fc-type-room');
        classes.push(statusClass(props.status));
        if (props.is_own) classes.push('aria-fc-own');
        return classes;
      },
      eventContent: function (arg) {
        const props = arg.event.extendedProps || {};
        const wrapper = document.createElement('div');
        wrapper.className = 'aria-fc-event-inner';

        const header = document.createElement('div');
        header.className = 'aria-fc-event-title';
        header.textContent = props.room_name || arg.event.title;
        wrapper.appendChild(header);

        if (arg.timeText) {
          const meta = document.createElement('div');
          meta.className = 'aria-fc-event-meta';
          const subtitle = !props.redacted && props.purpose ? arg.timeText + ' · ' + props.purpose : arg.timeText;
          meta.textContent = subtitle;
          wrapper.appendChild(meta);
        }

        return { domNodes: [wrapper] };
      },
      events: function (fetchInfo, successCallback, failureCallback) {
        setLoading(true);
        setError('');
        setEmpty(false);

        const params = new URLSearchParams({
          start: fetchInfo.startStr,
          end: fetchInfo.endStr,
          booking_type: activeType,
        });
        if (activeRoomId && activeRoomId !== 'all') {
          params.set('room_id', activeRoomId);
        }

        fetch(opts.endpoint + '?' + params.toString(), {
          credentials: 'same-origin',
          headers: { Accept: 'application/json' },
        })
          .then(function (resp) {
            if (!resp.ok) {
              throw new Error('Failed to load schedule (HTTP ' + resp.status + ')');
            }
            return resp.json();
          })
          .then(function (data) {
            const list = Array.isArray(data) ? data : [];
            setLoading(false);
            setEmpty(list.length === 0);
            successCallback(list);
          })
          .catch(function (err) {
            setLoading(false);
            setError(err && err.message ? err.message : 'Unable to load schedule.');
            failureCallback(err);
          });
      },
      eventClick: function (info) {
        info.jsEvent.preventDefault();
        openDetailDialog(info.event);
      },
      dateClick: function (info) {
        if (!opts.enableDateClickBooking) return;
        const clickedDate = getDateWithoutTime(new Date(info.date));
        const nowDate = getDateWithoutTime(new Date());
        if (clickedDate < nowDate) {
          if (window.showToast) {
            window.showToast('warning', 'Cannot select past date.');
          }
          return;
        }
        const dateOnly = info.dateStr.slice(0, 10);
        if (activeType === 'event') {
          window.dispatchEvent(new CustomEvent('open-ebook-modal'));
          const s = document.getElementById('ebookstart');
          const e = document.getElementById('ebookend');
          if (s) s.value = dateOnly;
          if (e) e.value = dateOnly;
        } else {
          window.dispatchEvent(new CustomEvent('open-rbook-modal'));
          const s = document.getElementById('rbookstart');
          const e = document.getElementById('rbookend');
          if (s) s.value = dateOnly;
          if (e) e.value = dateOnly;
        }
      },
    });

    typePills.forEach(function (btn) {
      btn.addEventListener('click', function () {
        const nextType = btn.dataset.calendarTypePill || 'all';
        if (nextType === activeType) return;
        activeType = nextType;
        updateTypePillsUI();
        calendar.refetchEvents();

        if (opts.discoveryTarget && window.htmx) {
          const discType = activeType === 'event' ? 'e' : 'r';
          window.htmx.ajax('GET', '/rooms/discovery?type=' + discType, opts.discoveryTarget);
        }
      });
    });

    if (roomSelect) {
      roomSelect.addEventListener('change', function () {
        activeRoomId = roomSelect.value || 'all';
        calendar.refetchEvents();
      });
    }

    if (retryBtn) {
      retryBtn.addEventListener('click', function () {
        calendar.refetchEvents();
      });
    }

    // Refresh calendar when a booking is created/cancelled via HTMX
    document.body.addEventListener('refreshRoomStatus', function () {
      calendar.refetchEvents();
    });

    updateTypePillsUI();
    calendar.render();
    return calendar;
  }

  window.AriaCalendar = { mount: mount };
})(window, document);

'use strict'

function blockedDatesPanel() {
  const path = '/api/admin/blocked-dates'
  const format = new Intl.DateTimeFormat('cs-CZ', { dateStyle: 'long', timeZone: 'UTC' })
  const label = date => format.format(new Date(date + 'T00:00:00Z'))
  const status = el('div', { role: 'status' })
  const errors = el('div')
  const listing = el('div')
  const from = field('Od data', 'start_date', '', { type: 'date', min: pragueCalendarDate(), required: true })
  const to = field('Do data', 'end_date', '', { type: 'date', hint: 'Pro jediný den nechte pole prázdné. Rozsah může zahrnovat až 366 dní.' })
  const form = el('form', { onsubmit: addDates },
    el('p', { class: 'section-note' }, 'Blokace zastaví rozvoz i osobní odběr ve vybraných dnech a zruší dosud nevyřízené objednávky na tyto termíny.'),
    el('div', { class: 'form-grid' }, from, to),
    el('button', { type: 'submit', class: 'button danger' }, 'Zablokovat termín'))
  const controls = el('fieldset', { class: 'blocked-controls', 'aria-label': 'Správa blokovaných termínů' }, form,
    el('div', { class: 'blocked-list-heading' }, el('h3', {}, 'Blokované dny a zrušené objednávky'),
      button('Obnovit seznam', () => run(load), 'small')),
    status, errors, listing)
  const panel = el('details', { class: 'panel settings-panel blocked-dates' },
    el('summary', {}, 'Blokované termíny'), controls)
  panel.addEventListener('toggle', () => {
    if (panel.open) {
      setLimits()
      run(load)
    }
  })
  form.elements.start_date.addEventListener('input', setLimits)
  return panel

  function setLimits() {
    const start = form.elements.start_date
    const end = form.elements.end_date
    start.min = pragueCalendarDate()
    end.min = start.value || start.min
    if (start.value) {
      const last = Math.min(start.valueAsNumber + 365 * 86400000, Date.UTC(9999, 11, 31))
      end.max = new Date(last).toISOString().slice(0, 10)
    } else {
      end.removeAttribute('max')
    }
  }

  async function run(work) {
    if (controls.disabled) return
    controls.disabled = true
    errors.replaceChildren()
    try {
      await work()
    } catch (error) {
      errors.append(errorBox(error))
    } finally {
      status.replaceChildren()
      controls.disabled = false
    }
  }

  function change(work) {
    return run(async () => {
      try {
        await work()
      } catch (error) {
        errors.append(errorBox(error.status ? error : 'Spojení se přerušilo. Ověřte výsledek v seznamu.'))
      }
      await load()
    })
  }

  async function load() {
    listing.replaceChildren()
    status.textContent = 'Načítám blokované termíny…'
    const { days } = await api(path, { cache: 'no-store' })
    if (!days.length) {
      listing.replaceChildren(el('p', { class: 'hint' }, 'Žádné blokované termíny.'))
      return
    }
    const rows = days.map(({ date, cancelled_orders }) => {
      const release = button('Uvolnit den', () => change(() => removeDate(date)), 'small')
      release.setAttribute('aria-label', 'Uvolnit den ' + label(date))
      return el('li', {}, el('div', { class: 'blocked-day-heading' },
        el('strong', {}, el('time', { datetime: date }, label(date))), release),
        cancelled_orders.length
          ? el('ul', { class: 'blocked-orders', 'aria-label': 'Zrušené objednávky' }, cancelled_orders.map(order =>
            el('li', {}, button(order.number, () => orderDialog(order.id), 'small'),
              order.refund_required ? badge('Je třeba vrátit platbu', 'unpaid') : null)))
          : el('p', { class: 'hint' }, 'Žádné zrušené objednávky.'))
    })
    listing.replaceChildren(el('ul', { class: 'blocked-days' }, rows))
  }

  function addDates(event) {
    event.preventDefault()
    setLimits()
    if (controls.disabled || !form.reportValidity()) return
    const start = form.elements.start_date.value
    const end = form.elements.end_date.value || start
    const range = start === end ? label(start) : label(start) + ' až ' + label(end)
    if (!confirm('Zablokovat ' + range + ' a zrušit všechny dosud nevyřízené objednávky na tento termín?')) return
    change(async () => {
      status.textContent = 'Blokuji termín…'
      await api(path, { method: 'POST', body: JSON.stringify({ start_date: start, end_date: end }) })
      form.reset()
      setLimits()
      notify('Termín byl zablokován.')
    })
  }

  async function removeDate(date) {
    await api(path + '/' + encodeURIComponent(date), { method: 'DELETE' })
    notify('Den byl uvolněn. Dříve zrušené objednávky zůstávají zrušené.')
  }
}

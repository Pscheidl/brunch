'use strict'

let pendingProductOrderWrite = Promise.resolve()

async function loadAdminProducts() {
  // Navigating back to the catalog during a save must also see its result.
  await pendingProductOrderWrite
  return api('/api/admin/products', { cache: 'no-store' })
}

function productOrderPhoto(product) {
  const path = product.images?.[0] || product.image
  if (path) return el('img', { class: 'catalog-photo', src: path.startsWith('/') ? path : '/' + path,
    alt: '', loading: 'lazy', decoding: 'async', draggable: 'false' })
  // These six original products use the storefront's snack atlas as their fallback.
  const atlas = ['Avokádový kváskový sendvič', 'Jogurt, granola & lesní ovoce', 'Hummus bowl se zeleninou',
    'Banánový chlebíček', 'Celozrnný bagel s lučinou', 'Pomeranč, mrkev & zázvor']
  const tile = atlas.indexOf(product.name)
  if (tile < 0) return el('span', { class: 'product-order-placeholder' }, 'Brunch Era')
  const photo = el('span', { class: 'product-order-atlas' })
  photo.style.backgroundPosition = `${(tile % 3) * 50}% ${Math.floor(tile / 3) * 100}%`
  return photo
}

async function productOrderPage() {
  const loadActive = async () => (await loadAdminProducts()).filter(product => product.active)
  let products = await loadActive()
  let locked = false
  const grid = el('ol', { class: 'product-order-grid', start: 0, 'aria-label': 'Pořadí produktů v obchodě' })
  const emptyList = empty('V nabídce zatím není žádné zboží.', 'Zobrazovat můžete produkty označené „Zobrazovat v nabídce“.')
  const status = el('p', { class: 'product-order-status', role: 'status' })
  const retry = button('Načíst aktuální pořadí', () => reconcile(), 'small')
  retry.hidden = true
  const cards = new Map()
  const ids = list => list.map(product => product.id)
  const sameOrder = (a, b) => Array.isArray(a) && a.length === b.length && a.every((id, i) => id === b[i])

  function makeCard(product) {
    const earlier = button('←', () => step(-1), 'small')
    const later = button('→', () => step(1), 'small')
    function step(direction) {
      const index = products.findIndex(item => item.id === product.id)
      move(index, index + direction, direction)
    }
    earlier.title = 'Posunout dříve'
    later.title = 'Posunout později'
    earlier.setAttribute('aria-label', earlier.title)
    later.setAttribute('aria-label', later.title)
    const position = el('span', { class: 'product-order-position' })
    const photo = el('div', { class: 'product-order-handle photo-frame', 'data-drag-handle': true, 'aria-hidden': 'true' }, productOrderPhoto(product))
    const row = el('li', { 'data-product-id': product.id, tabindex: -1 }, photo,
      el('h2', {}, product.name), el('p', { class: 'order-price' }, money(product.price_cents), el('small', {}, ' / ks')),
      el('div', { class: 'order-card-controls' }, position, el('div', {}, earlier, later)))
    return { row, position, earlier, later }
  }
  function updateControls() {
    grid.setAttribute('aria-busy', String(locked))
    products.forEach((product, index) => {
      const card = cards.get(product.id)
      card.position.textContent = `Pozice ${index}`
      card.row.draggable = !locked && products.length > 1
      card.earlier.disabled = locked || index === 0
      card.later.disabled = locked || index === products.length - 1
    })
  }
  function render() {
    grid.replaceChildren(...products.map(product => {
      if (!cards.has(product.id)) cards.set(product.id, makeCard(product))
      return cards.get(product.id).row
    }))
    emptyList.hidden = products.length > 0
    updateControls()
  }
  function feedback(message, error = false) {
    status.classList.toggle('error', error)
    status.textContent = message
  }
  async function reconcile(expected, stale) {
    locked = true
    retry.hidden = true
    feedback('Načítám aktuální pořadí…')
    try {
      products = await loadActive()
      cards.clear()
      locked = false
      grid.hidden = false
      render()
      if (expected && sameOrder(ids(products), expected)) feedback('Pořadí je uložené.')
      else if (stale) feedback('Nabídka se mezitím změnila. Zobrazuji aktuální pořadí. Přesun můžete zopakovat.')
      else if (expected) feedback('Přesun se neuložil. Zobrazuji aktuální pořadí. Přesun můžete zopakovat.', true)
      else feedback('Aktuální pořadí je načtené.')
    } catch (error) {
      if (!grid.isConnected) return
      grid.hidden = true
      emptyList.hidden = true
      feedback('Aktuální pořadí se nepodařilo ověřit. Před dalším přesunem ho načtěte znovu.', true)
      retry.hidden = false
    }
  }
  async function move(from, to, keyboardDirection) {
    if (locked || from < 0 || from === to || to < 0 || to >= products.length) return
    const previous = ids(products)
    const [moved] = products.splice(from, 1)
    products.splice(to, 0, moved)
    const expected = ids(products)
    locked = true
    render()
    const activeCard = cards.get(moved.id)
    if (keyboardDirection) activeCard.row.focus({ preventScroll: true })
    feedback('Ukládám pořadí…')
    const write = api('/api/admin/products/order', { method: 'PUT',
      body: JSON.stringify({ previous_ids: previous, product_ids: expected }) })
    pendingProductOrderWrite = write.catch(() => {})
    try {
      const result = await write
      if (!sameOrder(result?.product_ids, expected)) throw new Error('Pořadí vyžaduje ověření.')
      locked = false
      updateControls()
      feedback(`Pořadí uloženo. ${moved.name} je na pozici ${to}.`)
      if (keyboardDirection && document.activeElement === activeCard.row) {
        const next = keyboardDirection < 0 ? activeCard.earlier : activeCard.later
        const other = keyboardDirection < 0 ? activeCard.later : activeCard.earlier
        const focus = next.disabled ? other : next
        focus.focus()
      }
    } catch (error) {
      if (grid.isConnected) await reconcile(expected, error.status === 409)
    }
  }

  enableReordering(grid, () => !locked && products.length > 1, move)
  render()
  return [header('Pořadí zboží', 'Přetáhněte produkt na novou pozici nebo použijte šipky. Změny se ihned ukládají do nabídky obchodu.',
    el('a', { class: 'button small', href: '#products' }, 'Zpět na zboží a ceny')),
    el('div', { class: 'order-feedback' }, status, retry), emptyList, grid]
}

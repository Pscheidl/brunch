'use strict'

async function siteSettingsPage() {
  const [settings, shopSettings] = await Promise.all([api('/api/admin/site-settings'), api('/api/admin/settings')])
  const submit = el('button', { type: 'submit', class: 'button primary' }, 'Uložit a zveřejnit')
  const form = el('form', { class: 'panel site-settings-editor', onsubmit: event => saveForm(event, async data => {
    notice.hidden = true
    form.querySelector('[data-form-error]')?.remove()
    submit.disabled = true
    try {
      Object.assign(settings, await api('/api/admin/site-settings', { method: 'PUT', body: JSON.stringify({
        version: settings.version,
        ...Object.fromEntries(['public_contact_email', 'public_contact_phone', 'seller_name', 'seller_address', 'seller_ico', 'delivery_area_label'].map(key => [key, String(data.get(key) || '').trim()]))
      }) }))
      notify('Nastavení webu bylo zveřejněno.')
    } finally { submit.disabled = false }
  }) },
  el('section', { class: 'contact-fields' }, el('h2', {}, 'Veřejné kontakty a provozovatel'),
    el('p', { class: 'section-note' }, 'Tyto údaje se zobrazí zákazníkům na webu. Vyplňte skutečné ověřené údaje. Znění obchodních podmínek upravte zvlášť v jejich sekci, aby zůstala zachována historie přijatých verzí.'),
    el('div', { class: 'form-grid' },
      field('Název provozovatele', 'seller_name', settings.seller_name || '', { maxlength: 200 }),
      field('IČO provozovatele', 'seller_ico', settings.seller_ico || '', { maxlength: 8, inputmode: 'numeric', pattern: '[0-9]{8}' }),
      field('Sídlo provozovatele', 'seller_address', settings.seller_address || '', { kind: 'textarea', maxlength: 500, full: true }),
      field('Veřejný kontaktní e-mail', 'public_contact_email', settings.public_contact_email || '', { type: 'email', maxlength: 254 }),
      field('Veřejný kontaktní telefon', 'public_contact_phone', settings.public_contact_phone || '', { type: 'tel', maxlength: 40 }),
      field('Oblast rozvozu pro zákazníky', 'delivery_area_label', settings.delivery_area_label || '', { maxlength: 200, full: true, placeholder: 'Například Praha 1 až 5', hint: 'Krátký srozumitelný popis. Skutečnou dostupnost stále určují povolená PSČ v sekci Oblasti rozvozu.' })
    )), el('div', { class: 'actions' }, submit))
  return [header('Obecné nastavení webu', 'Veřejné kontakty a pravidla objednávek.', button('Obnovit', renderPage)), banquetMinimumForm(shopSettings), form]
}

function banquetMinimumForm(settings) {
  const minimum = field('Minimální množství banketního pečiva celkem', 'banquet_minimum_quantity', settings.banquet_minimum_quantity ?? 30, {
    type: 'number', min: 1, max: 4950, step: 1, required: true,
    hint: 'Počet kusů za celou objednávku. Sčítají se pouze výrobky označené jako banketní pečivo. Objednávky bez banketního pečiva tento limit nemají.'
  })
  const input = minimum.querySelector('input')
  const hint = minimum.querySelector('.hint')
  hint.id = 'banquet-minimum-hint'
  input.setAttribute('aria-describedby', hint.id)
  const form = el('form', { class: 'panel settings-panel banquet-settings', 'aria-labelledby': 'banquet-settings-title', onsubmit: event => saveForm(event, async data => {
    notice.hidden = true
    form.querySelector('[data-form-error]')?.remove()
    const quantity = Number(data.get('banquet_minimum_quantity'))
    if (!Number.isInteger(quantity) || quantity < 1 || quantity > 4950) throw new Error('Společné minimum banketního pečiva musí být celé číslo od 1 do 4950 kusů.')
    input.disabled = true
    try {
      const payload = {
        delivery_fee_cents: settings.delivery_fee_cents, free_delivery_from_cents: settings.free_delivery_from_cents,
        order_email: settings.order_email, additional_order_emails: settings.additional_order_emails,
        delivery_slots: settings.delivery_slots, version: settings.version, banquet_minimum_quantity: quantity
      }
      Object.assign(settings, await api('/api/admin/settings', { method: 'PUT', body: JSON.stringify(payload) }))
      input.value = settings.banquet_minimum_quantity
      notify('Minimum banketního pečiva bylo uloženo.')
    } catch (error) {
      if (error.status === 409) error.message = 'Nastavení mezitím změnil jiný správce. Poznamenejte si rozepsané změny a načtěte aktuální údaje tlačítkem Obnovit v záhlaví stránky.'
      throw error
    } finally { input.disabled = false }
  }) }, el('h2', { id: 'banquet-settings-title' }, 'Banketní pečivo'), minimum)
  form.append(el('div', { class: 'actions' }, el('button', { type: 'submit', class: 'button primary' }, 'Uložit minimum banketního pečiva')))
  return form
}

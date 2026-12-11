'use strict'

async function smtpSettingsDialog() {
  const body = openDialog('Nastavení SMTP')
  body.append(el('p', { class: 'loading', role: 'status' }, 'Načítám nastavení SMTP…'))
  try {
    const settings = await api('/api/admin/mail/smtp', { cache: 'no-store' })
    if (!dialog.open || !body.isConnected) return
    if (!settings.editable) {
      body.replaceChildren(el('p', {}, `Odchozí server: ${settings.host}, port ${settings.port}.`),
        el('p', { class: 'hint' }, 'Úpravy SMTP jsou na tomto serveru vypnuté.'))
      return
    }
    const form = smtpSettingsForm(settings)
    body.replaceChildren(form)
    form.elements.host.focus()
  } catch (error) {
    if (dialog.open && body.isConnected) body.replaceChildren(errorBox(error), button('Zkusit znovu', smtpSettingsDialog))
  }
}

function smtpSettingsForm(settings) {
  const ports = [[587, '587 · STARTTLS'], [465, '465 · TLS']]
  const selectedPort = ports.some(([port]) => port === settings.port) ? settings.port : ''
  if (!selectedPort) ports.unshift(['', `Vyberte port (nyní ${settings.port})`])
  const test = el('button', { type: 'submit', class: 'button' }, 'Ověřit připojení')
  const save = el('button', { type: 'submit', class: 'button primary' }, 'Ověřit a uložit')
  const status = el('p', { class: 'hint', role: 'status' })
  const passwordHint = el('small', { class: 'hint', id: 'smtp-password-hint' })
  const passwordField = field('Heslo ke schránce', 'password', '', {
    type: 'password', autocomplete: 'new-password', 'aria-describedby': passwordHint.id
  })
  passwordField.append(passwordHint)
  const form = el('form', { autocomplete: 'off', oninput: updateRequirements, onsubmit: submit },
    field('SMTP server', 'host', settings.host, { required: true, spellcheck: 'false', autocapitalize: 'none',
      hint: 'U WEDOSu najdete název SMTP serveru v detailu hostingu v části Adresy služeb.' }),
    el('div', { class: 'form-grid' },
      selectField('Port a zabezpečení', 'port', ports, selectedPort, { required: true }),
      field('Uživatelské jméno', 'username', settings.username, { required: true, spellcheck: 'false', autocapitalize: 'none',
        hint: 'U WEDOSu zadejte celou e-mailovou adresu schránky.' })),
    passwordField,
    el('p', { class: 'hint' }, 'Adresu v poli Od nastavíte v sekci E-maily přes Změnit odesílatele.'),
    status,
    el('div', { class: 'actions' }, button('Zrušit', () => dialog.close()), test, save))
  updateRequirements()
  return form

  function updateRequirements() {
    const fields = form.elements
    const reusePassword = settings.can_reuse_password && fields.host.value.trim().toLowerCase() === settings.host.toLowerCase()
      && Number(fields.port.value) === settings.port && fields.username.value.trim() === settings.username
    fields.password.required = !reusePassword
    passwordHint.textContent = reusePassword
      ? 'Prázdné pole zachová dosavadní heslo.'
      : 'Zadejte heslo pro tento server a uživatelské jméno.'
    status.textContent = ''
    form.querySelector('[data-form-error]')?.remove()
  }

  async function submit(event) {
    event.preventDefault()
    if (test.disabled) return
    const saving = event.submitter === save
    const fields = form.elements
    const payload = { host: fields.host.value.trim(), port: Number(fields.port.value),
      username: fields.username.value.trim(), version: settings.version }
    if (fields.password.value) payload.password = fields.password.value
    for (const control of fields) control.disabled = true
    form.querySelector('[data-form-error]')?.remove()
    status.textContent = saving ? 'Ověřuji připojení před uložením…' : 'Ověřuji připojení a přihlášení…'
    try {
      await api(saving ? '/api/admin/mail/smtp' : '/api/admin/mail/smtp/test', {
        method: saving ? 'PUT' : 'POST', body: JSON.stringify(payload)
      })
      if (!dialog.open || !form.isConnected) return
      if (saving) {
        fields.password.value = ''
        dialog.close()
        notify('Nastavení SMTP bylo ověřeno a uloženo.')
      } else {
        status.textContent = 'Připojení i přihlášení k SMTP serveru proběhly úspěšně.'
      }
    } catch (error) {
      if (dialog.open && form.isConnected) {
        status.textContent = ''
        formError(form, error)
      }
    } finally {
      for (const control of fields) control.disabled = false
    }
  }
}

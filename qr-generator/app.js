document.addEventListener('DOMContentLoaded', () => {
  const SERVER_URL = window.location.protocol.startsWith('http')
    ? window.location.origin
    : 'http://localhost:3000';

  const serverStatus = document.getElementById('serverStatus');
  const storeForm = document.getElementById('storeForm');
  const storeNameInput = document.getElementById('storeNameInput');
  const slugPreview = document.getElementById('slugPreview');
  const categorySelect = document.getElementById('categorySelect');
  const reviewUrlInput = document.getElementById('reviewUrlInput');
  const submitBtn = document.getElementById('submitBtn');

  const emptyResult = document.getElementById('emptyResult');
  const resultBox = document.getElementById('resultBox');
  const resultCat = document.getElementById('resultCat');
  const resultName = document.getElementById('resultName');
  const storeUrlInput = document.getElementById('storeUrlInput');
  const copyUrlBtn = document.getElementById('copyUrlBtn');
  const qrImg = document.getElementById('qrImg');
  const openStoreBtn = document.getElementById('openStoreBtn');
  const downloadQrBtn = document.getElementById('downloadQrBtn');

  const storesBody = document.getElementById('storesBody');
  const refreshBtn = document.getElementById('refreshBtn');
  const toast = document.getElementById('toast');

  let toastTimer = null;

  function showToast(msg) {
    toast.textContent = msg;
    toast.classList.add('show');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toast.classList.remove('show'), 3000);
  }

  function slugify(text) {
    const clean = text
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/(^-|-$)/g, '');
    return clean || 'your-store';
  }

  storeNameInput.addEventListener('input', () => {
    slugPreview.textContent = `/${slugify(storeNameInput.value)}`;
  });

  function showStoreResult({ name, category, storeUrl, dataUrl }) {
    emptyResult.classList.add('hidden');
    resultBox.classList.remove('hidden');

    resultName.textContent = name;
    resultCat.textContent = category.toUpperCase();
    storeUrlInput.value = storeUrl;
    qrImg.src = dataUrl;
    openStoreBtn.href = storeUrl;
    downloadQrBtn.href = dataUrl;
    downloadQrBtn.download = `${slugify(name)}-review-qr.png`;
  }

  async function loadCategories() {
    try {
      const res = await fetch(`${SERVER_URL}/api/categories`);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      if (!data.success) throw new Error(data.error);

      serverStatus.className = 'status-pill online';
      serverStatus.textContent = 'Server Online';

      categorySelect.innerHTML = '<option value="" disabled selected>-- Select Category --</option>';
      data.data.forEach((cat) => {
        const opt = document.createElement('option');
        opt.value = cat.name;
        opt.textContent = cat.display_name;
        categorySelect.appendChild(opt);
      });
    } catch {
      serverStatus.className = 'status-pill offline';
      serverStatus.textContent = 'Server Offline';
      categorySelect.innerHTML = '<option value="" disabled selected>Server unavailable</option>';
    }
  }

  async function loadStores() {
    storesBody.innerHTML = '<tr><td colspan="5" class="center muted">Loading stores...</td></tr>';
    try {
      const res = await fetch(`${SERVER_URL}/api/businesses`);
      const data = await res.json();
      if (!data.success) throw new Error(data.error);

      const list = data.data || [];
      if (list.length === 0) {
        storesBody.innerHTML = '<tr><td colspan="5" class="center muted">No stores listed yet.</td></tr>';
        return;
      }

      storesBody.innerHTML = '';
      list.forEach((biz) => {
        const storeUrl = `${SERVER_URL}/${biz.id}`;
        const tr = document.createElement('tr');

        const tdName = document.createElement('td');
        const strong = document.createElement('strong');
        strong.textContent = biz.name;
        tdName.appendChild(strong);

        const tdLink = document.createElement('td');
        const link = document.createElement('a');
        link.href = storeUrl;
        link.target = '_blank';
        link.rel = 'noopener';
        link.textContent = `/${biz.id}`;
        tdLink.appendChild(link);

        const tdCat = document.createElement('td');
        const catSpan = document.createElement('span');
        catSpan.className = 'cat-pill';
        catSpan.textContent = biz.category;
        tdCat.appendChild(catSpan);

        const tdScans = document.createElement('td');
        tdScans.textContent = `${biz.total_scans || 0}`;

        const tdActions = document.createElement('td');
        const actions = document.createElement('div');
        actions.className = 'actions-cell';

        const copyBtn = document.createElement('button');
        copyBtn.type = 'button';
        copyBtn.className = 'btn btn-sm btn-secondary';
        copyBtn.textContent = 'Copy Link';
        copyBtn.addEventListener('click', async () => {
          await navigator.clipboard.writeText(storeUrl);
          showToast(`Copied ${storeUrl}`);
        });

        const qrBtn = document.createElement('button');
        qrBtn.type = 'button';
        qrBtn.className = 'btn btn-sm btn-outline';
        qrBtn.textContent = 'QR / Link';
        qrBtn.addEventListener('click', async () => {
          const qrRes = await fetch(`${SERVER_URL}/api/businesses/${encodeURIComponent(biz.id)}/qr`);
          const qrData = await qrRes.json();
          if (qrData.success) {
            showStoreResult({
              name: biz.name,
              category: biz.category,
              storeUrl: qrData.storeUrl || storeUrl,
              dataUrl: qrData.dataUrl
            });
          }
        });

        const delBtn = document.createElement('button');
        delBtn.type = 'button';
        delBtn.className = 'btn btn-sm btn-danger';
        delBtn.textContent = 'Delete';
        delBtn.addEventListener('click', async () => {
          if (!confirm(`Delete ${biz.name}?`)) return;
          const delRes = await fetch(`${SERVER_URL}/api/businesses/${encodeURIComponent(biz.id)}`, {
            method: 'DELETE'
          });
          const delData = await delRes.json();
          if (delData.success) {
            showToast('Store deleted');
            loadStores();
          }
        });

        actions.append(copyBtn, qrBtn, delBtn);
        tdActions.appendChild(actions);

        tr.append(tdName, tdLink, tdCat, tdScans, tdActions);
        storesBody.appendChild(tr);
      });
    } catch (err) {
      storesBody.innerHTML = '';
      const tr = document.createElement('tr');
      const td = document.createElement('td');
      td.colSpan = 5;
      td.className = 'center muted';
      td.textContent = `Error loading stores: ${err.message}`;
      tr.appendChild(td);
      storesBody.appendChild(tr);
    }
  }

  storeForm.addEventListener('submit', async (e) => {
    e.preventDefault();
    const name = storeNameInput.value.trim();
    const category = categorySelect.value;
    const review_link = reviewUrlInput.value.trim();

    if (!name || !category || !review_link) {
      showToast('Please fill in Store Name, Category, and Google Review URL.');
      return;
    }

    submitBtn.disabled = true;
    submitBtn.textContent = 'Creating...';

    try {
      const res = await fetch(`${SERVER_URL}/api/generate-qr`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ name, category, review_link })
      });
      const data = await res.json();
      if (!data.success) throw new Error(data.error || 'Failed to create store');

      const qr = data.qr;
      showStoreResult({
        name: qr.name,
        category: qr.category,
        storeUrl: qr.storeUrl || `${SERVER_URL}/${qr.business_id}`,
        dataUrl: qr.dataUrl
      });

      storeForm.reset();
      slugPreview.textContent = '/your-store';
      showToast(`Created /${qr.business_id}`);
      loadStores();
    } catch (err) {
      showToast(`Error: ${err.message}`);
    } finally {
      submitBtn.disabled = false;
      submitBtn.textContent = 'Create Store Link';
    }
  });

  copyUrlBtn.addEventListener('click', async () => {
    if (!storeUrlInput.value) return;
    await navigator.clipboard.writeText(storeUrlInput.value);
    showToast('Store link copied!');
  });

  refreshBtn.addEventListener('click', loadStores);

  loadCategories();
  loadStores();
});

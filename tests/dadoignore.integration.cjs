const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {nativeApp} = require('./native_app.cjs');

(async () => {
    const rules = {version: 1, rules: [
        {path: 'bulk', level: 'summary', reason: 'Dataset'},
        {path: 'cache', level: 'ignore', reason: 'Generated output'},
    ]};
    const app = await nativeApp({openPanel: false, setup(project) {
        fs.mkdirSync(path.join(project, 'bulk'));
        fs.mkdirSync(path.join(project, 'cache'));
        for (let i = 0; i < 6001; i++) fs.writeFileSync(path.join(project, 'bulk', `${i}.txt`), 'data');
        fs.writeFileSync(path.join(project, 'cache', 'output.txt'), 'generated');
        fs.writeFileSync(path.join(project, '.dadoignore'), JSON.stringify(rules));
    }});
    try {
        const page = app.page;
        const bulk = page.locator('#folder-scene g[aria-label="bulk"]');
        await bulk.waitFor();
        assert.equal(await page.locator('#folder-scene g[aria-label="cache"]').count(), 0);
        assert.equal(await page.locator('#folder-scene g[aria-label="0.txt"]').count(), 0);
        await bulk.focus();
        await page.keyboard.press('Enter');
        await page.locator('#folder-scene g[aria-label="6001 files"]').click();
        await page.getByRole('searchbox', {name:'Search files', exact:true}).fill('0.txt');
        await page.locator('.file-browser').getByRole('button', {name:'0.txt', exact:true}).waitFor();
        await page.waitForFunction(() => document.querySelectorAll('#scene-nodes > g').length <= 2000);
        fs.writeFileSync(path.join(app.project, '.dadoignore'), 'invalid');
        await page.waitForFunction(() => document.querySelector('.status-activity')?.textContent.includes('Invalid .dadoignore'));
        await page.waitForTimeout(3500);
        assert.equal(await page.locator('.status-activity').getAttribute('data-state'), 'error');
        assert.equal(await page.locator('.status-activity [role=progressbar]').count(), 0);
        assert.equal(fs.readFileSync(path.join(app.project, '.dadoignore'), 'utf8'), 'invalid');
        fs.writeFileSync(path.join(app.project, '.dadoignore'), JSON.stringify(rules));
        await page.waitForFunction(() => document.querySelector('.status-activity')?.dataset.state !== 'error' || document.querySelector('.status-activity')?.textContent.includes('Choose a small model'));
        assert.deepEqual(app.errors, []);
        console.log('Native folder rules passed: collapsed large folder, direct navigation, hidden cache, stable error and recovery.');
    } finally {
        await app.close();
        console.log(`Verification fixture: ${app.fixture}`);
    }
})().catch(error => { console.error(error); process.exit(1); });

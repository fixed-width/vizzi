// Shared user actions for the map switcher and its secondary controls.
export async function switchMap(page, label, choice) {
  await page.getByRole('button', {name:/^Switch map/}).click();
  const dialog=page.getByRole('dialog');
  if (label==='Discovery method') {
    await dialog.getByLabel(label).selectOption(choice);
    await dialog.getByRole('button',{name:/^Open system /}).first().click();
  } else {
    await dialog.getByRole('button',{name:'Open system '+choice.label,exact:true}).click();
  }
  await page.getByRole('button', {name:/^Switch map/,disabled:false}).waitFor();
}

export async function mapTool(page, name) {
  await page.getByText('Map tools',{exact:true}).click();
  await page.getByRole('button',{name,exact:true}).click();
}

export function reasons(page) {
  return page.getByRole('group',{name:'Connection reasons'});
}

export function mapFormat(page) {
  return page.getByRole('combobox',{name:'Map format'});
}

export function connectionType(page) {
  return page.getByRole('combobox',{name:'Connection type'});
}

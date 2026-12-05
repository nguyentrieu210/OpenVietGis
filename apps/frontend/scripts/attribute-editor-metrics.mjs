export function measureAttributeEditor(dialog) {
  return dialog.evaluate(editor => {
    const size = element => {
      const rect = element.getBoundingClientRect();
      return [Math.round(rect.width), Math.round(rect.height)];
    };
    return {
      dialog: size(editor),
      fields: Array.from(editor.querySelectorAll(".ovg-form-field > input, .ovg-form-field > select"), size)
    };
  });
}

// Whether a focused input is a sign-in field. The AutoFill key and the focus
// reporter both use it; autofill.rs gives it to each as `signIn`. Fields for
// a new password or a one-time code are not sign-in fields.
(input) => {
  const named = /user|login|email|account/i;
  const purpose = input.autocomplete.toLowerCase();
  if (/\b(new-password|one-time-code)\b/.test(purpose)) return false;
  if (input.type === "password") return true;
  if (!["text", "email", "tel"].includes(input.type)) return false;
  if (/\b(username|email)\b/.test(purpose)) return true;
  const password = 'input[type="password"]';
  if (input.form) return input.form.querySelector(password) !== null;
  return (
    (input.type === "email" || named.test(input.name) || named.test(input.id)) &&
    input.getRootNode().querySelector(password) !== null
  );
}

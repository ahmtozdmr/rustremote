// Fills in the login form of a web tab. `origin`, `u`, `p` and `hide` are added by `web.rs`.
//
// Only pages of the connection's own origin are touched: the page itself and
// frames of the same origin (HPE iLO has its form in one). A frame of another
// site cannot be read from here and never gets the login.
//
// With `hide` the password is one the person must not see: it stays dots, also
// if the page has a button that shows it, and leaves the form after the login.
function (origin, u, p, hide) {
  if (location.origin !== origin) return;
  if (window.__rustremoteAutoLogin) return;
  window.__rustremoteAutoLogin = true;
  var KEY = "__rustremote_autologin_" + location.host;
  try { if (sessionStorage.getItem(KEY)) return; } catch (e) {}

  // Slow management controllers take a while to build their login page.
  var EVERY_MS = 250, TRIES = 120;
  var LOGIN = /log.?in|log.?on|sign.?in|giri\u015f|giris|oturum|anmeld|submit|btn.?ok/i;
  var OTHER = /forgot|unut|reset|cancel|iptal|sso|saml|openid|register|help|yard\u0131m|language/i;
  var stopped = false;

  function list(nodes) { return Array.prototype.slice.call(nodes); }
  function shown(el) { return !!(el.offsetWidth || el.offsetHeight || el.getClientRects().length); }

  function windows(win, out, depth) {
    try {
      if (win.location.origin !== location.origin && win.location.protocol !== "about:") return out;
      if (win.document && win.document.body) out.push(win);
    } catch (e) { return out; }
    for (var i = 0; depth < 4 && i < win.frames.length; i++) windows(win.frames[i], out, depth + 1);
    return out;
  }

  function setVal(el, v) {
    var win = el.ownerDocument.defaultView;
    var d = Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype, "value");
    if (d && d.set) d.set.call(el, v); else el.value = v;
    el.dispatchEvent(new win.Event("input", { bubbles: true }));
    el.dispatchEvent(new win.Event("change", { bubbles: true }));
  }

  // Proxmox products ask for the realm in a list of its own and refuse
  // "root@pam" as a user name. Returns null on other pages, false while the
  // list is loading or was just changed.
  function realm(win) {
    var field, button;
    try {
      field = win.Ext.ComponentQuery.query("field[name=realm]").filter(function (f) { return f.rendered && f.isVisible(true); })[0];
      button = win.Ext.ComponentQuery.query("button[reference=loginButton]")[0];
      if (!field || !field.store) return null;
      if (!field.store.getCount() || !field.getValue()) return false;
      var at = u.lastIndexOf("@");
      var wanted = at > 0 ? u.slice(at + 1) : u === "root" ? "pam" : "";
      var known = !!wanted && field.store.findExact("realm", wanted) >= 0;
      if (known && field.getValue() !== wanted) {
        field.setValue(wanted);
        return false;
      }
      return { user: known && at > 0 ? u.slice(0, at) : u, button: button && button.el && button.el.dom };
    } catch (e) { return null; }
  }

  function says(el) {
    var text = [el.innerText, el.value, el.title, el.id, el.name, el.getAttribute("aria-label")].join(" ");
    return text.length < 200 && LOGIN.test(text) && !OTHER.test(text);
  }
  function usable(el) { return shown(el) && !el.disabled && el.getAttribute("aria-disabled") !== "true"; }

  // The form's own submit button, else the closest one that says so.
  function button(pass) {
    var form = pass.form;
    if (form) {
      var submits = list(form.querySelectorAll("button,input")).filter(function (b) {
        return (b.type === "submit" || b.type === "image") && usable(b);
      });
      if (submits.length) return submits.filter(says)[0] || submits[0];
    }
    for (var box = pass.parentElement; box; box = box.parentElement) {
      var hit = list(box.querySelectorAll('button,input[type="submit"],input[type="button"],input[type="image"],[role="button"],a')).filter(function (b) {
        return usable(b) && says(b);
      })[0];
      if (hit) return hit;
    }
    return null;
  }

  function enter(pass) {
    var win = pass.ownerDocument.defaultView;
    ["keydown", "keypress", "keyup"].forEach(function (type) {
      var e = new win.KeyboardEvent(type, { key: "Enter", code: "Enter", bubbles: true, cancelable: true });
      ["keyCode", "which"].forEach(function (name) { Object.defineProperty(e, name, { get: function () { return 13; } }); });
      pass.dispatchEvent(e);
    });
  }

  function keepHidden(pass) {
    var doc = pass.ownerDocument, win = doc.defaultView;
    // Runs before the page is drawn again.
    new win.MutationObserver(function () {
      if (pass.type !== "password") pass.type = "password";
    }).observe(pass, { attributes: true, attributeFilter: ["type"] });
    // The eye that Edge draws into password fields.
    try {
      var sheet = new win.CSSStyleSheet();
      sheet.insertRule("input::-ms-reveal { display: none !important; }");
      doc.adoptedStyleSheets = list(doc.adoptedStyleSheets).concat(sheet);
    } catch (e) {}
    // The page has read it by then; it stays if the login was refused.
    setTimeout(function () { setVal(pass, ""); }, 3000);
  }

  function attempt(win) {
    var special = realm(win);
    if (special === false) return false;
    var doc = win.document;
    var fields = list(doc.querySelectorAll('input[type="password"]')).filter(shown);
    // Two or more: a form that sets a new password.
    if (fields.length !== 1 || fields[0].disabled || fields[0].readOnly) return false;
    var pass = fields[0];
    var scope = pass.form || doc;
    var sel = 'input[type="text"],input[type="email"],input[name*="user" i],input[id*="user" i],input[name*="login" i],input:not([type])';
    var users = list(scope.querySelectorAll(sel)).filter(function (e) {
      return e !== pass && !/^(checkbox|radio|button|submit|hidden|image)$/.test(e.type) && shown(e) && !e.disabled && !e.readOnly &&
        (e.compareDocumentPosition(pass) & 4 /* DOCUMENT_POSITION_FOLLOWING */);
    });
    var user = users[users.length - 1];
    if (user) setVal(user, special ? special.user : u);
    if (hide) keepHidden(pass);
    setVal(pass, p);
    try { sessionStorage.setItem(KEY, "1"); } catch (e) {}
    setTimeout(function () {
      var btn = (special && special.button) || button(pass);
      if (btn) btn.click();
      else if (pass.form && pass.form.requestSubmit) pass.form.requestSubmit();
      else enter(pass);
    }, 200);
    return true;
  }

  function look() {
    var all = windows(window, [], 0);
    all.forEach(function (win) {
      if (win.__rustremoteTyping) return;
      win.__rustremoteTyping = true;
      // Whoever has started to type wants to log in by hand.
      win.document.addEventListener("keydown", function (e) { if (e.isTrusted) stopped = true; }, true);
    });
    return stopped || all.some(attempt);
  }

  if (look()) return;
  var tries = 0;
  var timer = setInterval(function () { if (look() || ++tries > TRIES) clearInterval(timer); }, EVERY_MS);
}

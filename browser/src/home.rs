//! Página inicial (home) e construção dos dados injetados nela.
//! Regra de privacidade: home **privada** nunca recebe recentes do perfil
//! normal — a remoção acontece aqui, não só na chamada.

use crate::profile::Profile;
use crate::shields::InterceptStats;
use crate::storage::Entry;

pub const START_HTML: &str = r#"<!doctype html><html lang="pt-BR"><head><meta charset="utf-8">
<title>Nova aba</title>
<style>
  *{box-sizing:border-box}
  body{margin:0;min-height:100vh;color:#eef0f3;font-family:"Segoe UI",system-ui,sans-serif;
    background:
      radial-gradient(900px 480px at 50% -8%, rgba(251,84,43,.20), transparent 62%),
      radial-gradient(700px 420px at 88% 108%, rgba(66,133,244,.13), transparent 60%),
      linear-gradient(180deg,#17191e 0%,#101216 100%)}
  .top{display:flex;justify-content:space-between;align-items:center;padding:16px 22px}
  .brand{display:flex;align-items:center;gap:9px;font-weight:600;font-size:14px;color:#c9ced6}
  .brand svg{width:20px;height:20px}
  .stats{display:flex;align-items:center;gap:7px;font-size:12.5px;color:#aeb6c2;
    border:1px solid #2c313a;background:rgba(255,255,255,.04);padding:6px 12px;border-radius:999px}
  .stats b{color:#ff7a52;font-weight:600}
  main{display:flex;flex-direction:column;align-items:center;padding:3.5vh 20px 30px}
  .logo{width:76px;height:76px;border-radius:22px;display:flex;align-items:center;justify-content:center;
    background:linear-gradient(145deg,#ff7a45,#e83a1f);box-shadow:0 14px 36px rgba(232,58,31,.35);margin-bottom:18px}
  .logo svg{width:42px;height:42px}
  h1{font-size:31px;font-weight:700;margin:0;letter-spacing:-.3px}
  h1 .rust{color:#ff7a52}
  #clock{margin:7px 0 0;color:#9aa3b2;font-size:14.5px}
  form{display:flex;gap:8px;width:min(660px,92vw);margin-top:26px;align-items:center}
  select{padding:12px 10px;border-radius:999px;border:1px solid #333945;background:#20242c;color:#c9ced6;
    font-size:13.5px;outline:none;cursor:pointer}
  input{flex:1;padding:14px 20px;border-radius:999px;border:1px solid #333945;background:#20242c;
    color:#eef0f3;font-size:16px;outline:none;box-shadow:0 10px 26px rgba(0,0,0,.28)}
  input:focus{border-color:#ff7a52}
  input::placeholder{color:#6f7887}
  button.go{padding:14px 26px;border-radius:999px;border:0;background:linear-gradient(145deg,#ff7a45,#e83a1f);
    color:#fff;font-size:15px;font-weight:600;cursor:pointer;box-shadow:0 10px 24px rgba(232,58,31,.28)}
  button.go:hover{filter:brightness(1.08)}
  .grid{display:flex;gap:14px;margin-top:34px;flex-wrap:wrap;justify-content:center}
  .tile{display:flex;flex-direction:column;align-items:center;gap:8px;background:none;border:0;cursor:pointer;color:#c9ced6;font-size:13px}
  .tile .ic{width:52px;height:52px;border-radius:16px;display:flex;align-items:center;justify-content:center;
    font-size:21px;font-weight:700;color:#fff;transition:transform .12s ease}
  .tile:hover .ic{transform:translateY(-3px)}
  #recentsWrap{width:min(660px,92vw);margin-top:38px;display:none}
  #recentsWrap h2{font-size:13px;font-weight:600;color:#8b94a5;text-transform:uppercase;letter-spacing:.08em;margin:0 0 10px}
  .rec{display:flex;flex-direction:column;align-items:flex-start;gap:1px;width:100%;text-align:left;
    padding:10px 14px;margin-bottom:6px;border-radius:12px;border:1px solid transparent;background:rgba(255,255,255,.03);
    color:#eef0f3;cursor:pointer}
  .rec:hover{border-color:#333945;background:rgba(255,255,255,.06)}
  .rec small{color:#7d8698;font-size:12px}
  footer{margin-top:auto;padding:18px;color:#5f6879;font-size:12.5px;text-align:center}
  kbd{border:1px solid #333945;border-bottom-width:2px;border-radius:5px;padding:0 5px;font-family:inherit;background:#20242c}
</style></head><body>
<header class="top">
  <div class="brand">
    <svg viewBox="0 0 24 24" fill="none"><path d="M12 2l8 3v6c0 5-3.4 9.3-8 11-4.6-1.7-8-6-8-11V5l8-3z" fill='#fb542b'/></svg>
    Prism Browser
  </div>
  <div class="stats">
    <svg width="13" height="13" viewBox="0 0 24 24" fill="none"><path d="M12 2l8 3v6c0 5-3.4 9.3-8 11-4.6-1.7-8-6-8-11V5l8-3z" stroke='#ff7a52' stroke-width="2"/></svg>
    <span id="stats">proteção ativa</span>
  </div>
</header>
<main>
  <div class="logo">
    <svg viewBox="0 0 24 24" fill="none"><path d="M12 2l8 3v6c0 5-3.4 9.3-8 11-4.6-1.7-8-6-8-11V5l8-3z" fill="white" opacity=".96"/><path d="M9 9.2l3 6.8 3-6.8" stroke='#e83a1f' stroke-width="2.2" stroke-linecap="round"/></svg>
  </div>
  <h1>Prism<span class="rust"> Browser</span></h1>
  <div id="clock"></div>
  <form id="f">
    <select id="engine" title="Mecanismo de busca">
      <option value="brave" selected>Brave</option>
      <option value="google">Google</option>
      <option value="ddg">DuckDuckGo</option>
      <option value="bing">Bing</option>
      <option value="custom">Personalizada</option>
    </select>
    <input id="q" placeholder="Buscar ou digitar um endereço (ex: github.com)" autofocus>
    <button class="go" type="submit">Buscar</button>
  </form>
  <div class="grid">
    <button class="tile" data-url="https://www.google.com"><span class="ic" style="background:#4285f4">G</span>Google</button>
    <button class="tile" data-url="https://www.youtube.com"><span class="ic" style="background:#ff0033">▶</span>YouTube</button>
    <button class="tile" data-url="https://github.com"><span class="ic" style="background:#2d333b">GH</span>GitHub</button>
    <button class="tile" data-url="https://pt.wikipedia.org"><span class="ic" style="background:#636363">W</span>Wikipedia</button>
    <button class="tile" data-url="https://mail.google.com"><span class="ic" style="background:#34a853">✉</span>Gmail</button>
  </div>
  <section id="recentsWrap"><h2>Visitados recentemente</h2><div id="recents"></div></section>
</main>
<footer>Privado por desenho · histórico só neste computador · pressione <kbd>/</kbd> para buscar</footer>
<script>
  var engines = {
    brave: "https://search.brave.com/search?q=",
    google: "https://www.google.com/search?q=",
    ddg: "https://duckduckgo.com/?q=",
    bing: "https://www.bing.com/search?q=",
    custom: "https://search.brave.com/search?q="
  };
  function go(v){
    if(!v) return;
    var url;
    var engine = document.getElementById('engine').value;
    if(/^https?:\/\//i.test(v)) url=v;
    else if(!/\s/.test(v) && v.indexOf('.')>-1) url='https://'+v;
    else if(engine === 'custom' && engines.custom.indexOf('{query}') > -1)
      url = engines.custom.replace('{query}', encodeURIComponent(v));
    else url = (engines[engine] || engines.brave) + encodeURIComponent(v);
    window.ipc.postMessage('nav:'+url);
  }
  document.getElementById('f').addEventListener('submit', function(e){
    e.preventDefault(); go(document.getElementById('q').value.trim());
  });
  document.querySelectorAll('.tile').forEach(function(b){
    b.addEventListener('click', function(){ window.ipc.postMessage('nav:'+b.dataset.url); });
  });
  document.addEventListener('keydown', function(e){
    var q = document.getElementById('q');
    if(e.key === '/' && document.activeElement !== q){ e.preventDefault(); q.focus(); q.select(); }
  });
  function tick(){
    var d = new Date(), h = d.getHours();
    var g = h < 12 ? "Bom dia" : (h < 18 ? "Boa tarde" : "Boa noite");
    document.getElementById('clock').textContent =
      g + " · " + d.toLocaleTimeString("pt-BR", {hour: "2-digit", minute: "2-digit"});
  }
  tick(); setInterval(tick, 20000);
  window.__homeData = function(data){
    if(data.customSearch) engines.custom = data.customSearch;
    document.getElementById('stats').innerHTML =
      "<b>" + data.blocked + "</b> bloqueadas · " + data.seen + " requisições verificadas";
    var wrap = document.getElementById('recentsWrap');
    var box = document.getElementById('recents');
    box.innerHTML = "";
    if(data.recents && data.recents.length){
      wrap.style.display = "block";
      data.recents.forEach(function(r){
        var b = document.createElement('button');
        b.className = 'rec';
        var t = document.createElement('span'); t.textContent = r.title || r.url;
        var s = document.createElement('small'); s.textContent = r.url;
        b.appendChild(t); b.appendChild(s);
        b.addEventListener('click', function(){ window.ipc.postMessage('nav:' + r.url); });
        box.appendChild(b);
      });
    }
  };
</script></body></html>"#;

/// Dados injetados na home via `window.__homeData(...)`.
/// Para perfil privado: recentes sempre vazios (mesmo se a chamada passar dados)
/// e estatísticas somente do próprio perfil.
pub fn home_data(
    profile: Profile,
    stats: &InterceptStats,
    recentes: &[Entry],
) -> serde_json::Value {
    let (seen, blocked, _avg_us) = stats.snapshot(profile);
    let recentes: Vec<Entry> = if profile.is_private() {
        Vec::new()
    } else {
        recentes.to_vec()
    };
    serde_json::json!({
        "seen": seen,
        "blocked": blocked,
        "recents": recentes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shields::InterceptStats;

    #[test]
    fn home_privada_nao_recebe_recentes_normais() {
        let stats = InterceptStats::new();
        stats.record(Profile::Normal, 1000, true);
        stats.record(Profile::Private, 1000, false);
        let recentes = vec![Entry {
            url: "https://segredo.com/".into(),
            title: "S".into(),
            folder: String::new(),
        }];

        let v_priv = home_data(Profile::Private, &stats, &recentes);
        assert_eq!(v_priv["recents"].as_array().unwrap().len(), 0);
        assert_eq!(v_priv["seen"], 1);
        assert_eq!(v_priv["blocked"], 0);

        let v_norm = home_data(Profile::Normal, &stats, &recentes);
        assert_eq!(v_norm["recents"].as_array().unwrap().len(), 1);
        assert_eq!(v_norm["blocked"], 1);
    }
}

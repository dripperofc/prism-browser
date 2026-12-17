//! Página inicial (home) e construção dos dados injetados nela.
//! Regra de privacidade: home **privada** nunca recebe recentes do perfil
//! normal — a remoção acontece aqui, não só na chamada.
//!
//! Direção visual (decisão do usuário, 2026-12-16): minimalista tipo
//! Brave/Edge — escuro neutro e flat (sem gradientes coloridos), busca
//! simples ao centro, atalhos com favicons reais, recentes compactos.
//! Tokens em `:root`, foco visível, `prefers-reduced-motion`, escala de 4px.

use crate::profile::Profile;
use crate::shields::InterceptStats;
use crate::storage::Entry;

pub const START_HTML: &str = r##"<!doctype html><html lang="pt-BR"><head><meta charset="utf-8">
<title>Nova aba</title>
<meta name="description" content="Página inicial do Prism Browser: busca, atalhos e visitados recentemente.">
<style>
/* Hallmark stamp — surface: absolute; posture: restrained; nav: top bar; footer: privacy note; hero: centred search; theme: by request (minimal dark) */
  :root{
    --bg:#0f1115;
    --panel:#161921;
    --panel-hover:#1c212a;
    --border:#242a35;
    --accent:#ff6a3d;
    --text:#e8eaed;
    --muted:#8b93a1;
    --ink:#0f1115;
    --font:"Segoe UI",system-ui,-apple-system,BlinkMacSystemFont,sans-serif;
    --radius-pill:999px;
    --radius-tile:14px;
    --shadow:0 8px 24px rgba(0,0,0,.35);
    --accent-dark:#e85a2f;
    --accent-glow:rgba(255,106,61,.35);
    --accent-glow-soft:rgba(255,106,61,.25);
    --on-accent:#fff6f1;
    --brand-google:#4285F4;
    --brand-google-red:#EA4335;
    --brand-google-green:#34A853;
    --brand-google-yellow:#FBBC05;
    --brand-youtube:#FF0000;
    --brand-github:#24292F;
    --brand-wiki:#202F3E;
    --brand-brave:#FB542B;
    --brand-ddg:#DE5833;
    --brand-bing:#00A4EF;
    --brand-amazon:#FF9900;
    --brand-netflix:#E50914;
    --brand-spotify:#1DB954;
    --brand-instagram:#C13584;
    --brand-x:#E8EAED;
    --brand-reddit:#FF4500;
    --brand-discord:#5865F2;
  }
  *{box-sizing:border-box}
  html,body{overflow-x:clip}
  body{margin:0;min-height:100vh;color:var(--text);font-family:var(--font);background:var(--bg);
    display:flex;flex-direction:column}
  button{font-family:inherit;border:0;background:transparent;cursor:pointer}
  button:focus-visible,input:focus-visible,select:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
  button:active{transform:translateY(1px)}
  button:disabled{opacity:.55;background:var(--panel);color:var(--muted);cursor:not-allowed}
  .top{display:flex;justify-content:space-between;align-items:center;padding:16px 24px}
  .brand{display:flex;align-items:center;gap:10px;font-size:13px;font-weight:700;color:var(--muted);letter-spacing:.3px;text-transform:uppercase}
  .brand svg{width:18px;height:18px;color:var(--accent)}
  .stats{display:flex;align-items:center;gap:8px;font-size:12px;color:var(--muted);
    background:var(--panel);border:1px solid var(--border);padding:5px 14px;border-radius:var(--radius-pill)}
  .stats b{color:var(--accent);font-weight:700}
  .stats svg{width:13px;height:13px;color:var(--accent)}
  main{flex:1;display:flex;flex-direction:column;align-items:center;padding:56px 24px 32px;width:100%}
  .hero{display:flex;align-items:center;gap:14px}
  .logo{display:grid;place-items:center;width:40px;height:40px;color:var(--accent)}
  .logo svg{width:28px;height:28px}
  h1{font-size:26px;font-weight:700;margin:0;letter-spacing:-.3px;text-wrap:balance}
  #clock{margin:10px 0 0;color:var(--muted);font-size:13px;letter-spacing:.2px}
  form{display:flex;gap:10px;width:min(700px,92vw);margin-top:34px}
  select{height:52px;padding:0 18px;border-radius:var(--radius-pill);border:1px solid var(--border);
    background:var(--panel);color:var(--text);font-size:14px;cursor:pointer}
  input{flex:1;height:52px;padding:0 24px;border-radius:var(--radius-pill);border:1px solid var(--border);
    background:var(--panel);color:var(--text);font-size:16px;outline:none}
  input::placeholder{color:var(--muted)}
  input:focus{background:var(--panel-hover)}
  button.go{height:52px;padding:0 28px;border-radius:var(--radius-pill);background:linear-gradient(135deg,var(--accent),var(--accent-dark));
    color:var(--on-accent);font-size:15px;font-weight:700;box-shadow:0 4px 12px var(--accent-glow)}
  button.go:hover{filter:brightness(1.05)}
  button.go:active{transform:none}
  .grid{display:flex;gap:16px;margin-top:44px;flex-wrap:wrap;justify-content:center}
  .tile{display:flex;flex-direction:column;align-items:center;gap:10px;width:68px;height:80px;background:var(--panel);
    border:1px solid var(--border);border-radius:var(--radius-tile);color:var(--muted);font-size:11.5px;
    padding-top:10px;padding-bottom:6px;transition:transform .15s ease,box-shadow .15s ease,border-color .15s ease}
  .tile:hover{transform:translateY(-2px);border-color:var(--accent);box-shadow:0 12px 28px var(--accent-glow-soft)}
  .tile:active{transform:translateY(0)}
  .tile .ic{width:40px;height:40px;border-radius:10px;display:grid;place-items:center;background:var(--panel-hover);
    border:1px solid var(--border);transition:background-color .15s ease}
  .tile svg{width:20px;height:20px;display:block}
  .tile:hover .ic{background:var(--accent)}
  #recentsWrap{width:min(700px,92vw);margin-top:52px;display:none}
  #recentsWrap h2{font-size:13px;font-weight:700;color:var(--muted);margin:0 0 10px;letter-spacing:.3px;text-transform:uppercase}
  .rec{display:flex;align-items:center;gap:12px;width:100%;padding:10px 14px;margin-bottom:8px;border-radius:10px;
    border:1px solid transparent;background:transparent;color:var(--text);cursor:pointer;font-size:13.5px}
  .rec:hover{background:var(--panel);border-color:var(--border)}
  .rec .ic{width:32px;height:32px;border-radius:8px;background:var(--panel);border:1px solid var(--border);
    display:grid;place-items:center;flex-shrink:0}
  .rec svg{width:16px;height:16px;color:var(--muted)}
  .rec .txt{display:flex;flex-direction:column}
  .rec .txt b{font-size:13px;font-weight:600;color:var(--text)}
  .rec small{color:var(--muted);font-size:11.5px}
  footer{padding:20px 24px;color:var(--muted);font-size:12px;text-align:center;letter-spacing:.2px}
  kbd{border:1px solid var(--border);border-bottom-width:2px;border-radius:6px;padding:1px 6px;font-family:inherit;background:var(--panel)}
  @media (prefers-reduced-motion: reduce){
    *,*::before,*::after{transition:none !important;animation:none !important}
  }
</style></head><body>
<header class="top">
  <div class="brand">
    <svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="M12 2l8 3v6c0 5-3.4 9.3-8 11-4.6-1.7-8-6-8-11V5l8-3z" fill="currentColor"/></svg>
    Prism Browser
  </div>
  <div class="stats">
    <svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="M12 2l8 3v6c0 5-3.4 9.3-8 11-4.6-1.7-8-6-8-11V5l8-3z" stroke="currentColor" stroke-width="2"/></svg>
    <span id="stats">proteção ativa</span>
  </div>
</header>
<main>
  <div class="hero">
    <div class="logo">
      <svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="M12 2l8 3v6c0 5-3.4 9.3-8 11-4.6-1.7-8-6-8-11V5l8-3z" fill="currentColor"/><path d="M9 9.2l3 6.8 3-6.8" stroke="var(--bg)" stroke-width="2.2" stroke-linecap="round"/></svg>
    </div>
    <h1>Prism Browser</h1>
  </div>
  <div id="clock"></div>
  <form id="f">
    <select id="engine" title="Mecanismo de busca" aria-label="Mecanismo de busca">
      <option value="brave" selected>Brave</option>
      <option value="google">Google</option>
      <option value="ddg">DuckDuckGo</option>
      <option value="bing">Bing</option>
      <option value="custom">Personalizada</option>
    </select>
    <input id="q" placeholder="Buscar ou digitar um endereço (ex: github.com)" aria-label="Buscar ou digitar um endereço" autofocus>
    <button class="go" type="submit">Buscar</button>
  </form>
  <div class="grid">
    <button class="tile" data-url="https://www.google.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="none"><path d="M12 2c5.5 0 10 4.5 10 10s-4.5 10-10 10S2 17.5 2 12 6.5 2 12 2zm0 2a8 8 0 1 0 0 16 8 8 0 0 0 0-16z" fill="var(--brand-google)"/><path d="M12 5a7 7 0 0 1 7 7h-4a3 3 0 0 0-3-3zm0 0" fill="var(--brand-google-red)"/><path d="M12 12a7 7 0 0 1-7 7v-4a3 3 0 0 1 3-3zm0 0" fill="var(--brand-google-green)"/><path d="M12 19a7 7 0 0 1-7-7h4a3 3 0 0 0 3 3z" fill="var(--brand-google-yellow)"/></svg></span>Google</button>
    <button class="tile" data-url="https://www.youtube.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-youtube)"><path d="M10 15L15.2 12l-5.2-3V15zM20 4.4C19.4 2 15 2 10 2 5 2 3 4.4 3 7.8v8.4c0 3.4 2 5.8 7 5.8 5 0 7-2.4 7-5.8V7.8c0-3.4-2-5.8-7-5.8z"/></svg></span>YouTube</button>
    <button class="tile" data-url="https://github.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-github)"><path d="M12 0c-6.6 0-12 5.4-12 12 0 5.3 3.4 9.8 8.2 11.4 0.6 0.1 0.8-0.2 0.8-0.4 0-0.2 0-0.9 0-1.7 0-0.4 0-0.8 0-1.2-0.2 0-0.4 0-0.6 0-0.8-2.6 0.3-3.2-1.2-3.2-1.2s-0.8-2-0.8-2-0.6-1.5-0.6-1.5c-0.5-0.3-1.2-0.4-1.2-0.4-1 0.1 0.6 1 0.6 1 1 1.5 1.5 1 1.5 1 0.8 1.5 2.2 1.1 2.8 0.9 0.1-0.7 0.4-1.3 0.8-1.6-2.2-0.3-4.4-1.1-4.4-5 0-1.1 0.4-2.1 1.1-2.8-0.1-0.3-0.5-1.4 0-2.8 0 0 0.9-0.3 3 1.1a12 12 0 0 1 3-0.4c1 0 2 0.1 3 0.1 1 0 2-0.1 3-0.1 2 0 4 0.2 4 0.2 0.5 1.4 0.1 2.8 0 2.8-0.5 0-0.9-0.2-0.9-0.2 0.6 0.4 1 0.8 1.6 0.8 0.4 0 0.8-0.2 1.2-0.4C18.6 21.8 22 17.4 22 12.2 22 7.4 17.4 2.6 12 2.6z"/></svg></span>GitHub</button>
    <button class="tile" data-url="https://pt.wikipedia.org"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-wiki)"><path d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10 10-4.5 10-10S17.5 2 12 2zm0 18c-4.4 0-8-3.6-8-8s3.6-8 8-8 8 3.6 8 8-3.6 8-8 8z"/><path d="M8 16a2 2 0 0 1-2-2v-4a2 2 0 0 1 4 0v4a2 2 0 0 1-2 2zM16 16a2 2 0 0 0-2-2v-4a2 2 0 0 0-4 0v4a2 2 0 0 0 4-2v4a2 2 0 0 0 2 2zM10 14a2 2 0 0 0 2-2h4a2 2 0 0 0 0-4h-4a2 2 0 0 0-2 2z"/></svg></span>Wikipedia</button>
    <button class="tile" data-url="https://mail.google.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-google-red)"><path d="M22 6c0-1.1-0.9-2-2-2H4c-1.1 0-2 0.9-2 2v12c0 1.1 0.9 2 2 2h16c1.1 0 2-0.9 2-2V6zM2 12.2L12 4l10 8.2L12 20z"/><path d="M20 8.2L12 13l-8-4.8z" fill="none" stroke="var(--brand-google-red)" stroke-width="2"/></svg></span>Gmail</button>
    <button class="tile" data-url="https://search.brave.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-brave)"><path d="M12 2C7.6 2 4 5.6 4 10c0 4 3.4 7.3 7.6 8.1V12c0-1.1 0.9-2 2-2s2 0.9 2 2v6.1c4.2-0.8 7.6-4.1 7.6-8.1 0-4.4-3.6-8-8-8z"/></svg></span>Brave</button>
    <button class="tile" data-url="https://duckduckgo.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-ddg)"><path d="M20 12c0 4.4-3.6 8-8 8s-8-3.6-8-8 3.6-8 8-8 8 3.6 8 8zm-7 0c0-2.2-1.8-4-4-4s-4 1.8-4 4 1.8 4 4 4 4-1.8 4-4z"/></svg></span>DuckDuckGo</button>
    <button class="tile" data-url="https://www.bing.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-bing)"><path d="M12 2c5.5 0 10 4.5 10 10s-4.5 10-10 10S2 17.5 2 12 6.5 2 12 2zm0 18c-4.4 0-8-3.6-8-8s3.6-8 8-8 8 3.6 8 8-3.6 8-8 8z"/><path d="M12 6a6 6 0 0 0-6 6v4a6 6 0 0 0 12 0v-4a6 6 0 0 0-6-6z"/></svg></span>Bing</button>
    <button class="tile" data-url="https://www.amazon.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-amazon)"><path d="M3 12a9 9 0 0 1 18 0c0 5-3.5 9-8 9s-8-4-8-9zM13 20L9 16l4-4 4 4z"/></svg></span>Amazon</button>
    <button class="tile" data-url="https://www.netflix.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-netflix)"><path d="M22 6c0-1.1-0.9-2-2-2H4c-1.1 0-2 0.9-2 2v12c0 1.1 0.9 2 2 2h16c1.1 0 2-0.9 2-2V6zM4 8h16v8H4z"/></svg></span>Netflix</button>
    <button class="tile" data-url="https://open.spotify.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-spotify)"><path d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10 10-4.5 10-10S17.5 2 12 2zm0 18c-4.4 0-8-3.6-8-8s3.6-8 8-8 8 3.6 8 8-3.6 8-8 8z"/><path d="M10 13a3 3 0 0 1 3-3v6a3 3 0 0 1-3-3zm4 0a3 3 0 0 0-3-3v6a3 3 0 0 0 3-3z"/></svg></span>Spotify</button>
    <button class="tile" data-url="https://www.instagram.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-instagram)"><path d="M12 2C7.6 2 4 5.6 4 10s3.6 8 8 8 8-3.6 8-8-3.6-8-8-8zm0 16c-4.4 0-8-3.6-8-8s3.6-8 8-8 8 3.6 8 8-3.6 8-8 8zm0-12a2 2 0 1 0 0 4 2 2 0 0 0 0-4zm7 4a3 3 0 0 1-3 3h-4a3 3 0 0 1-3-3v-4a3 3 0 0 1 3-3h4a3 3 0 0 1 3 3z"/><circle cx="12" cy="10" r="1" fill="var(--text)"/></svg></span>Instagram</button>
    <button class="tile" data-url="https://x.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-x)"><path d="M18.2 4.4c-1.7 0.7-3.4 1.2-5.2 1.6 0.7-0.4 1.4-1 1.9-1.7-0.6 0.4-1.4 0.6-2.2 0.6-1.6 0-2.9-1.3-2.9-2.9 0-0.2 0-0.5 0.1-0.7-1-0.2-2-0.6-3-1 0.1 0 0.3 0.1 0.4 0.3C7 5.8 9.6 8 13 8c-0.8 0-1.6-0.2-2.2-0.6 0.4 0.7 1.2 1.2 2.1 1.3C11 13.5 7.5 14 4 14c0-0.2 0-0.5 0.1-0.7 0.3 0.5 0.7 1 1.2 1.3C4.8 16 4 16.6 4 16.6c0-0.2 0-0.4 0.1-0.7 0.5 0.1 1 0.2 1.5 0.2c-1-0.7-1.7-1.9-1.7-3.1 0-0.7 0.2-1.3 0.5-1.9 0.1-0.2 0.2-0.4 0.3-0.6-0.1 0-0.2 0.1-0.2 0.1 0 0.6 0.2 1.2 0.6 1.6-0.6-0.2-1.2-0.5-1.7-0.9 0 0 0.1 0 0.2 0.1c0.9 0.8 2 1.3 3.2 1.3C4.3 20.1 2.8 20 1.5 20c0.2 0 0.4 0 0.6 0.1c-0.7 0.4-1.5 0.7-2.3 0.7C0.3 20 0 19.7 0 19.3c0-0.4 0.1-0.7 0.2-1 0.7 0.8 1.6 1.3 2.6 1.3 0-0.2 0-0.5 0.1-0.7 0.3 0.5 0.7 1 1.2 1.3"/></svg></span>X</button>
    <button class="tile" data-url="https://www.reddit.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-reddit)"><path d="M12 2C7.6 2 4 5.6 4 10s3.6 8 8 8 8-3.6 8-8-3.6-8-8-8zm0 16c-4.4 0-8-3.6-8-8s3.6-8 8-8 8 3.6 8 8-3.6 8-8 8z"/><path d="M8 13a2 2 0 0 1-2-2v-2a2 2 0 0 1 4 0v2a2 2 0 0 1-2 2zm8 0a2 2 0 0 0-2-2v-2a2 2 0 0 0-4 0v2a2 2 0 0 0 4-2zm-4-4a4 4 0 0 0-4 4v2a4 4 0 0 0 8 0v-2a4 4 0 0 0-4-4z"/></svg></span>Reddit</button>
    <button class="tile" data-url="https://discord.com"><span class="ic"><svg aria-hidden="true" viewBox="0 0 24 24" fill="var(--brand-discord)"><path d="M12 2C7.6 2 4 5.6 4 10s3.6 8 8 8 8-3.6 8-8-3.6-8-8-8zm0 16c-4.4 0-8-3.6-8-8s3.6-8 8-8 8 3.6 8 8-3.6 8-8 8z"/><path d="M9 12a3 3 0 0 1-3-3v-3a3 3 0 0 1 6 0v3a3 3 0 0 1-3 3zM15 12a3 3 0 0 1-3-3v-3a3 3 0 0 1 6 0v3a3 3 0 0 1-3 3z"/></svg></span>Discord</button>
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
    else if(engine === 'custom' && engines.custom.indexOf("{query}") > -1)
      url = engines.custom.replace("{query}", encodeURIComponent(v));
    else url = (engines[engine] || engines.brave) + encodeURIComponent(v);
    window.ipc.postMessage("nav:"+url);
  }
  document.getElementById('f').addEventListener('submit', function(e){
    e.preventDefault(); go(document.getElementById('q').value.trim());
  });
  document.querySelectorAll('.tile').forEach(function(b){
    b.addEventListener('click', function(){ window.ipc.postMessage("nav:"+b.dataset.url); });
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
    if(data.showClock === false) document.getElementById('clock').style.display = 'none';
    if(data.showRecents === false) document.getElementById('recentsWrap').style.display = 'none';
    document.getElementById('stats').innerHTML =
      "<b>" + data.blocked + "</b> bloqueadas · " + data.seen + " requisições verificadas";
    var wrap = document.getElementById('recentsWrap');
    var box = document.getElementById('recents');
    box.innerHTML = "";
    if(data.recents && data.recents.length && data.showRecents !== false){
      wrap.style.display = "block";
      data.recents.forEach(function(r){
        var b = document.createElement('button');
        b.className = 'rec';
        var ic = document.createElement('span'); ic.className = 'ic';
        var svg = document.createElementNS('http://www.w3.org/2000/svg','svg');
        svg.setAttribute('viewBox','0 0 24 24'); svg.setAttribute('fill','none');
        var p = document.createElementNS('http://www.w3.org/2000/svg','path');
        p.setAttribute('d','M12 2L18 8V14c0 5-3.4 9.3-8 11-4.6-1.7-8-6-8-11V5l6-3z');
        p.setAttribute('fill','currentColor');
        svg.appendChild(p); ic.appendChild(svg);
        var txt = document.createElement('span'); txt.className = 'txt';
        var t = document.createElement('b'); t.textContent = r.title || r.url;
        var s = document.createElement('small'); s.textContent = r.url;
        txt.appendChild(t); txt.appendChild(s);
        b.appendChild(ic); b.appendChild(txt);
        b.addEventListener('click', function(){ window.ipc.postMessage("nav:" + r.url); });
        box.appendChild(b);
      });
    }
  };
</script></body></html>"##;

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
            ts: 0,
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

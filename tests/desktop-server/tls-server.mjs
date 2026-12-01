/** Isolated HTTPS front door for native/Desktop acceptance. No production CA or
 * listener is installed. It exposes only the supplied Web build and loopback API.
 */
import {createServer as httpsServer} from 'node:https';
import {request as httpRequest} from 'node:http';
import {createReadStream, readFileSync, statSync, realpathSync} from 'node:fs';
import {isAbsolute, resolve, sep} from 'node:path';
process.umask(0o077);
const file = process.env.OVG_DESKTOP_NATIVE_FIXTURE;
if (!file || !isAbsolute(file) || (statSync(file).mode & 0o077) !== 0)
  throw Error('A private isolated Desktop fixture is required');
const f = JSON.parse(readFileSync(file,'utf8'));
const expectedOrigin = 'https://desktop-acceptance.example.invalid';
if (f.origin !== expectedOrigin || f.tls_port !== 19443 || f.api_base_url !== 'http://127.0.0.1:18583')
  throw Error('Refusing an unexpected acceptance network');
const dist = realpathSync(f.web_dist);
const mime = {'.html':'text/html; charset=utf-8','.js':'text/javascript; charset=utf-8',
  '.css':'text/css; charset=utf-8','.json':'application/json','.svg':'image/svg+xml',
  '.png':'image/png','.woff2':'font/woff2','.wasm':'application/wasm','.ico':'image/x-icon'};
const sockets = new Set();
const server = httpsServer({key:readFileSync(f.tls_key),cert:readFileSync(f.tls_cert)},(req,res)=>{
  if (req.headers.host !== new URL(f.origin).host) {res.writeHead(421);res.end();return;}
  let url; try {url=new URL(req.url,f.origin);}catch{res.writeHead(400);res.end();return;}
  if (url.origin !== f.origin) {res.writeHead(400);res.end();return;}
  if (url.pathname.startsWith('/api/')) {
    const forward = httpRequest(new URL(url.pathname+url.search,f.api_base_url),
      {method:req.method,headers:{...req.headers,host:new URL(f.origin).host},timeout:30_000},upstream=>{
        res.writeHead(upstream.statusCode??502,upstream.headers);upstream.pipe(res);
      });
    forward.on('error',()=>{if(!res.headersSent)res.writeHead(502);res.end();});
    forward.on('timeout',()=>forward.destroy());
    req.on('aborted',()=>forward.destroy());
    req.pipe(forward);return;
  }
  if (req.method!=='GET' && req.method!=='HEAD') {res.writeHead(405);res.end();return;}
  const auth = ['/desktop/authorize','/desktop/callback','/mobile/authorize','/mobile/callback'].includes(url.pathname);
  let path;
  try {
    const relative = auth || url.pathname==='/' ? 'index.html' : decodeURIComponent(url.pathname).replace(/^\/+/, '');
    path=realpathSync(resolve(dist,relative));
    if (!path.startsWith(dist+sep) || !statSync(path).isFile()) throw Error();
  }catch{res.writeHead(404);res.end();return;}
  const ext = path.slice(path.lastIndexOf('.'));
  res.writeHead(200,{'content-type':mime[ext]??'application/octet-stream',
    'cache-control':'no-store','referrer-policy':'no-referrer','x-content-type-options':'nosniff'});
  if(req.method==='HEAD')res.end();else createReadStream(path).pipe(res);
});
server.on('connection',socket=>{sockets.add(socket);socket.once('close',()=>sockets.delete(socket));});
server.listen(f.tls_port,'127.0.0.1',()=>process.stdout.write('Isolated Desktop TLS listener ready on loopback19443\n'));
function close(){for(const socket of sockets)socket.destroy();server.close(()=>process.exit(0));}
process.on('SIGTERM',close);process.on('SIGINT',close);

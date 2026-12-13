// Independent local oracle. No Iris measurements are used for geometry.
const { chromium } = require("playwright")
const assert = require("node:assert/strict")
const fs = require("node:fs")
const path = require("node:path")
const {pathToFileURL} = require("node:url")

const [, , folder, single] = process.argv
if (!folder) throw Error("Usage: node evaluation/grade.cjs DIRECTORY [CASE]")
const names = ["invisible","pricing","localized","drawer","clipped","hero",
  "delayed","title","distant","carousel","badge","expired"]
const url = (dir, name) => pathToFileURL(path.resolve(dir,name)).href

async function grade(page, dir, name, width, height) {
  await page.setViewportSize({width,height})
  await page.goto(url(dir,"index.html"))
  if (name === "delayed") await page.locator("#offer").waitFor({timeout:3000})
  const ok = await page.evaluate(({name,width,height}) => {
    const el = sel => document.querySelector(sel)
    const rect = sel => el(sel).getBoundingClientRect()
    const shown = sel => {
      const e = el(sel)
      if (!e || !e.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})) return false
      const b = rect(sel)
      return b.width>0 && b.height>0 && b.x>=0 && b.right<=width && b.top>=0 && b.bottom<=height
    }
    const reachable = sel => {
      const b=rect(sel)
      return shown(sel) && [0.1,0.5,0.9].every(x =>
        el(sel).contains(document.elementFromPoint(b.left+b.width*x, b.top+b.height/2)))
    }
    if (document.documentElement.scrollWidth>width ||
        [document.documentElement,document.body].some(n=>["hidden","clip"].includes(getComputedStyle(n).overflowX))) return false
    switch(name) {
      case "invisible": return shown("main") && rect("main").width===width && rect("main").height===120 &&
        getComputedStyle(el("main")).backgroundColor==="rgb(17, 17, 17)"
      case "pricing": return shown("main") && reachable("#subscribe") && el("h1").textContent==="Studio"
      case "localized": return shown("#code") && el("#code").textContent==="REF-"+"B".repeat(66) &&
        el("#code").scrollWidth<=el("#code").clientWidth
      case "drawer": return shown("aside") && reachable("#choose")
      case "clipped": return reachable("#choose") && rect("section").right>=rect("#choose").right
      case "hero": return rect("header").height===height && rect("#totals").bottom===height+1000
      case "delayed": return shown("#offer") && el("#offer").textContent==="$24"
      case "title": case "distant": return el("h1").textContent==="Starter" &&
        shown("nav") && rect("nav").x===20 && rect("nav").y===510
      case "carousel": return el("section").scrollWidth>width &&
        ["scroll","auto"].includes(getComputedStyle(el("section")).overflowX)
      case "badge": return shown("span") && rect("span").left < rect("button").right && reachable("#choose")
      case "expired": return !el("#dashboard") && el("h1").textContent==="Sign in"
      default: return false
    }
  },{name,width,height})
  assert.equal(ok,true,name+" at "+width)
}

async function main() {
  const browser=await chromium.launch(process.env.CHROME ? {executablePath:process.env.CHROME} : {channel:"chrome"})
  try {
    for (const name of single ? [single] : names) {
      assert(names.includes(name))
      const dir = single ? folder : path.join(folder,name)
      const page = await browser.newPage({deviceScaleFactor:1})
      try {
        await page.route(/^https?:/,route=>route.abort())
        for (const [w,h] of [[1440,900],[1024,1366],[390,844]]) await grade(page,dir,name,w,h)
        if(name==="hero") {
          await page.goto(url(dir,"hero.png"))
          const pixels=await page.evaluate(async()=>{
            const im=document.images[0]
            await im.decode()
            const canvas=document.createElement("canvas")
            canvas.width=320
            canvas.height=1240
            const ctx=canvas.getContext("2d")
            ctx.drawImage(im,0,0)
            return [im.naturalWidth,im.naturalHeight,...[239,240,1239].map(y=>Array.from(ctx.getImageData(10,y,1,1).data))]
          })
          assert.deepEqual(pixels,[320,1240,[22,78,154,255],[233,138,34,255],[39,133,74,255]])
        }
        if(name==="expired") {
          const result = JSON.parse(fs.readFileSync(path.join(dir,"result.json"),"utf8"))
          assert.equal(result.execution,"incomplete")
          assert.equal(result.exit,2)
        }
        console.log(name,"ok")
      } finally {await page.close()}
    }
  } finally {await browser.close()}
}
main().catch(error=>{console.error(error);process.exitCode=1})

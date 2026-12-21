-- The camera drives right at 40 pixels a second, so every layer shows
-- its own speed: the sky stays, the mountains crawl, the bushes rush.
function process(self, dt)
  self.position = self.position + vec2(40 * dt, 0)
end

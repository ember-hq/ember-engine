-- Says when the tree's hinge breaks, and at what angle: the study's
-- model breaks it when the 70 degree notch closes.
function ready(self)
  self:connect("Hinge", "broken", "on_broken")
end

function on_broken(self)
  local hinge = self:get_node("Hinge")
  print(string.format("the hinge broke at %.0f degrees", hinge:angle()))
end

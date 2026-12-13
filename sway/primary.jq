# The first tiled leaf in the focused workspace. Ignore floating windows.
recurse(.nodes[]?)
| select(.type == "workspace" and any(recurse(.nodes[]?); .focused))
| .nodes[0]
| first(recurse(.nodes[]?) | select(.type == "con" and .nodes == []))
| select(.focused == false)
| .id

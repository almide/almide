import AlmideEditBelt.FlowTable

def main : IO Unit :=
  for row in AlmideFlow.tableRows do IO.println row

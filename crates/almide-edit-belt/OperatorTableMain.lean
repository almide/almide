import AlmideEditBelt.OperatorTable

def main : IO Unit :=
  for row in AlmideOperators.tableRows do IO.println row

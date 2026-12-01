title(1, /*Eu to impressionado*/)
/*
*/
title(2, /*de verdade*/)
italic(/*essa porra é sensacional bicho*/) /* */
bold(/*podemos automatizar TUDO*/)

/*

nota que dá pra rodar coisas dinâmicas:

*/
let rec factorial = fn(x)
  if x == 0 then
    1
  else
    x * factorial(x - 1)
  end

text(show(factorial(5)))
